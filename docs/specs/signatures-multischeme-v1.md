# Multi-Scheme Signatures Specification v1

**Status:** Part A (rules R1 to R9) describes code that exists and is enforced today. Part B (rules R10 to R22) is **proposed, not implemented**: no line of it is in the code.
**Decided, 2 December 2026 (founder), three things only:** (a) the default signature path uses the algorithm and parameter set of NSA's CNSA 2.0 suite; (b) the default scheme on the new chain, after the reset, is ML-DSA-87; (c) the second scheme is SLH-DSA, for accounts. **Everything else in Part B is proposed here and not decided:** the SLH-DSA parameter set, which roles are ML-DSA-87 only, availability from the first block, the removal of ML-DSA-65 at the reset, one scheme per validator, and no vote signed with both schemes.
**Version scope:** `postfiatl1v2` commit `c18af5593`, the tip of the branch `superstructure/manifests`. Every cited file, function, test and constant is read at that commit. It is not an ancestor of `main` (`bb28e8cef`); the two branches meet at `c3cf4670b`. Of what this spec cites, four files differ on `main`: `crates/node/src/consensus_artifacts.rs`, `validator_loop.rs`, `governance.rs` and `fastpay_committee_prepare.rs`; `programs/pft-lane-export` has a newer ELF there. Three paths do not exist on `main`: `formal/lean/crypto-provider`, `docs/specs/networking-v1.md` and `superstructure/signatures/component.toml`. The other cited files under `crates/`, `third_party/fips204`, `programs/` and `tools/` are the same on both.
**Component:** `signatures` (`superstructure/signatures/component.toml`)
**Code:** `crates/crypto_provider/src/lib.rs`, `crates/crypto_provider/src/address.rs`, `third_party/fips204` (vendored `fips204` 0.4.6), and the call sites listed in Section 4.
**Lean model:** `formal/lean/crypto-provider` (Lean 4.20.0; 21 theorems and 49 definitions pinned by fingerprint). It covers four of the 59 signing contexts, the prepared-key cache and address parsing. It does not model more than one scheme.
**Live status, checked 2 December 2026:** `postfiat-wan-devnet-2` runs ML-DSA-65 only. Nothing in Part B is active anywhere.
**Related:** the milestone page [Before the chain reset](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/pillars/11-before-the-reset.md) (branch `docs/big-milestone`, commit `24543a149`), decisions 1 to 3 and section 5. The earlier spec of this component, `docs/specs/mldsa-ntt-precompile-spec.md`, covers only ML-DSA-65 verification inside the SP1 egress guest.

## 1. What this spec does, and its limits

Every account transaction, validator vote, governance authorization, fast payment certificate and bridge certificate on the chain is signed with one scheme: ML-DSA-65 (FIPS 204). This spec does two things.

- **Part A** records where the code assumes ML-DSA-65: lengths, addresses, signing contexts, the check that refuses any other scheme, fees, validator keys, fast payments, and the verifiers that run inside SP1 proofs.
- **Part B** gives the rules for a chain that accepts more than one scheme. The chain will be reset. The address format and the transaction format can change at the reset and only then. So Part B is written as what the first block of the new chain must fix, and what governance may change afterwards.

### 1.1 Limits, stated first

- **Part B is a design.** No ML-DSA-87 or SLH-DSA key can sign anything on any network today. There is no test, no Lean theorem and no measurement of Part B in this repository.
- **"CNSA 2.0" here means the algorithm and the parameter set, nothing more.** CNSA 2.0 is NSA's requirement for United States National Security Systems. This chain is not one. The default path uses ML-DSA-87 in pure mode, which is what CNSA 2.0 lists for signatures. Four things are outside that claim, and Section 6.3 states each: the hash the chain uses, the SLH-DSA option, validation of the implementation, and every item in Section 1.2.
- **Consensus still rests on one lattice family.** Under this proposal, validator votes, governance authorizations, fast payment certificates and release signatures are ML-DSA-87 only. SLH-DSA is for accounts. If ML-DSA-87 signatures become forgeable without warning, this design does not protect the chain: blocks, amendments and the retirement of R21 are all authorized by the broken scheme. Whether validators get a non-lattice path is not decided; it is open item O10.
- **The account fallback works only with notice.** It protects an account that registered a fallback key in advance (R19), and only if governance retires ML-DSA-87 while its signatures are still unforgeable (R21). An account whose only key is a published ML-DSA key has no protection.
- **A second lattice scheme does not remove the dependency on lattices.** ML-DSA-65, ML-DSA-87 and FN-DSA all rest on structured lattices. Only SLH-DSA, of the schemes compared here, rests on hash functions alone.
- **Costs in Section 8 are arithmetic from standard sizes and from code structures.** The verify-time ratios are published benchmark figures from two machines. The cost inside SP1 proofs is an estimate, not a measurement.
- **Not everything in this product is post-quantum.** Section 1.2 lists what is not.

### 1.2 Cryptography in this repository that is not post-quantum

These are scope facts. Each row names a primitive that a large quantum computer would break, where it is used, and what it does there. ML-DSA and this spec do not change any of them.

| Primitive | Where | What it does |
| --- | --- | --- |
| Halo2 proofs over the Pallas and Vesta curves; RedPallas signatures; Pallas key agreement with ChaCha20-Poly1305 | `crates/privacy_orchard/`, `third_party/halo2_proofs`, `crates/node/src/orchard_state_application.rs`, `crates/node/src/orchard_policy_actions.rs` | The Orchard and Asset-Orchard private pool: spend authorization, proofs, note encryption |
| Groth16 over BN254 (the wrapper of every SP1 proof) | `crates/execution/src/nav_sp1_verifier.rs`, `crates/ethereum-contracts/src/PFTLFinalityVerifierV1.sol`, `solana/pfusdc-egress-verifier/src/lib.rs` | Verification of SP1 proofs on PFTL, on Ethereum and on Solana. The ML-DSA checks inside a proof are post-quantum; the proof that wraps them is not |
| secp256k1 ECDSA and Keccak-256 | `crates/node/src/ethereum_checkpoint_signing.rs`, `crates/node/src/vault_bridge_workflows.rs`, `crates/bridge/src/ethereum_receipt.rs`, `crates/ethereum-contracts/`, `crates/pft-token-contracts/` | Ethereum accounts, transactions and contracts on the bridge routes |
| BLS12-381 signatures | `programs/pfusdc-eth-ingress`, `programs/pfusdc-eth-mainnet-ingress`, `programs/pfeth-eth-mainnet-ingress`, `programs/pfusdc-ingress`, `programs/pfusdc-sol-ingress`, `programs/pfusdc-sol-mainnet-ingress` | Finality of Ethereum and Solana, checked inside ingress proofs |
| Ed25519 | `programs/pfusdc-arc-ingress/src/lib.rs`, `crates/arc-conformance/src/lib.rs`, `crates/node/src/validator_receipt.rs`, `solana/` | Arc validator quorum inside a proof; Solana programs; the validator two-key receipt, which pairs a legacy Ed25519 or secp256k1 key with an ML-DSA-65 key |
| Ed25519 or secp256k1 master keys (33 bytes) | `crates/types/src/genesis_registry.rs` | Fork master keys in the proposed genesis registry. Shadow schema only; grants no authority |
| secp256k1 Schnorr (BIP-340) | `crates/wallet_wasm/src/identity_signing.rs`, `crates/wallet_wasm/src/unified_kdf.rs` | Nostr identity proofs in the wallet |
| TLS 1.3 with classical key exchange (`rustls` with `ring`) | `crates/node/src/fastpay_rpc_v2.rs`; `wallet-caddy/` | The fast payment RPC listener; HTTPS in front of the wallet |
| X25519 inside a hybrid with ML-KEM-768 (X-Wing); a legacy X25519 mode | `wallet-proxy/message-protocol.js`, `python/postfiat_rpc/message_protocol.py` | Message protocol encryption. The hybrid stays secure while either half holds |
| ECDSA P-384 attestation documents | `tools/nav-reserve-proof/crates/reserve-proof-types/src/yolo_nitro.rs`, `tools/nav-reserve-proof/schwab-tee/` | Enclave attestation for reserve readers |
| RSA-2048 | `tools/nav-reserve-proof/crates/reserve-proof-types/src/yolo_nitro.rs`, `tools/nav-reserve-proof/schwab-tee/pftl_schwab_tee/nitro_cms.py`, `nitro_attestation.py` | The recipient key that an enclave's key service encrypts to |
| Ed25519 and secp256k1 of other chains | `tools/nav-reserve-proof/crates/reserve-proof-types/src/` (`solana_stake.rs`, `near_receipt.rs`, `evm_spot.rs` and others) | Reserve readers verify what the source chain signs |

Two more facts about transport:

- **The validator link has no key exchange and no encryption at this commit.** `crates/node/src/transport_protocol.rs` sends JSON frames over plain TCP and authenticates each envelope with an ML-DSA-65 signature (`validate_transport_envelope_auth`). ML-KEM is absent from it. `docs/specs/networking-v1.md` records this as an accepted boundary.
- **An encrypted link is proposed in pull request #370, open.** It uses ML-KEM-768 with X25519, SHA-256 and ChaCha20-Poly1305. Section 6.3 says what CNSA 2.0 would require there.

For contrast, post-quantum private payments (`crates/types/src/pq_payment.rs`, `tools/pft-binius-shielded-pq/`) use hash-based proofs, ML-KEM-1024, HMAC-SHA-384 and AES-256-GCM, with ML-DSA-65 spend authorization.

### 1.3 Out of scope

- The security proofs of ML-DSA and SLH-DSA, and the arithmetic of FIPS 204 and FIPS 205.
- Key custody: how a validator or an issuer stores a private key.
- Replacing any primitive in Section 1.2.
- The contents of the first-block parameters file other than its signature fields (milestone decision 3).

## 2. Rules

`n` is the number of validators. `q = floor(2n/3) + 1` is the quorum. "Refused" means the transaction gets a rejected receipt with the code shown, or the message is dropped with the error shown.

### 2.1 Part A: rules enforced today

| # | Rule |
| --- | --- |
| R1 | **One scheme.** The only accepted algorithm identifier is the string `ML-DSA-65`. A public key is exactly 1,952 bytes and a signature exactly 3,309 bytes. Any other length fails verification; it does not panic. |
| R2 | **A transaction names its scheme twice.** The signed text holds `signature_algorithm_id`; the envelope holds `algorithm_id`. A signed value other than `ML-DSA-65` is refused with `unsupported_signature_algorithm`. An envelope value that differs from the signed value is refused with `signature_algorithm_mismatch`. |
| R3 | **An address is a hash of the public key alone.** `address = "pf" + hex(first 20 bytes of SHA3-384("postfiat.address.v1" ‖ 0x00 ‖ public_key))`. The scheme is not an input. A sender whose key does not hash to `from` is refused with `sender_mismatch`. |
| R4 | **An account is bound to the first key that spends from it.** The first valid spend stores `public_key_hex` on the account. A later spend with another key is refused with `sender_mismatch`, because that key does not hash to the address (R3). `sender_key_mismatch` is a second check behind it: it is reached only when the presented key hashes to the address and still differs from the stored key. The account stores no algorithm identifier. No transaction changes the key. |
| R5 | **Signatures are separated by purpose and by chain.** Each signature is made with a FIPS 204 context string; an account transaction uses `postfiat-l1-v2/tx/v1`. The signed text of a transaction starts with a type tag and includes `chain_id`, `genesis_hash` and `protocol_version`. |
| R6 | **The fee follows size.** `minimum fee = max(1, ceil(weight / 512))` atoms, plus any state-expansion fee. For a transfer, `weight` is the length of the signed text plus the lengths of `algorithm_id`, `public_key_hex` and `signature_hex` as carried, in hex characters. There is no charge for verification time. A key over 4,096 hex characters or a signature over 8,192 is refused with `bad_transfer_envelope`, as is a key or signature that is empty, of odd length, uppercase or not hex. `TRANSFER_FEE_BYTE_QUANTUM` and `TRANSFER_FEE_PER_QUANTUM` are in `crates/execution/src/entrypoints.rs`. |
| R7 | **A validator's registry record names its scheme, and every consumer requires `ML-DSA-65`.** Each consensus vote carries the signer's public key and signature. A quorum certificate holds at least `q` votes; a commit holds a proposal and two quorum certificates. |
| R8 | **A fast payment certificate has no scheme field.** It holds the owner's key, the owner's signature and validator votes, each checked as ML-DSA-65. `verify_owned_certificate` has no length check of its own; a wrong length fails inside the ML-DSA-65 verifier. The binary RPC decoder refuses any key that is not 1,952 bytes and any signature that is not 3,309 bytes before verification. The JSON route `owned_sign` has no such check: it parses the order and calls `validate_owned_transfer_admission`, where a wrong length fails verification and returns `OwnerAuthFailed`. |
| R9 | **The verifier inside an SP1 proof is the same function.** With the feature `mldsa-guest-acceleration` it uses a cache of at most 64 prepared keys and returns the same result as the reference path for every input. |

### 2.2 Part B: rules for the new chain (proposed, not implemented)

Two things in this table are decided: ML-DSA-87 is the default (R11), and SLH-DSA is the second scheme, for accounts (part of R10). Every other rule, and every other part of R10, is proposed here and waits for a decision.

| # | Rule | Fixed at |
| --- | --- | --- |
| R10 | **The first block lists the allowed schemes, by role.** Accounts: `ML-DSA-87` and one SLH-DSA parameter set (R12). Proposed for the other roles, `ML-DSA-87` only: validators, governance, fast payments (the owner's key and the validators' votes), release signing and uptime observers. Proposed: the list is part of the signed parameters file that is hashed into the first block, both account schemes are on it from block 1, and `ML-DSA-65` is not on it. | first block |
| R11 | **The default is ML-DSA-87.** A wallet, a validator and every tool create ML-DSA-87 keys unless the user asks for SLH-DSA. | first block |
| R12 | **Proposed SLH-DSA parameter set: a category 5 "small" set, 256s.** Public key 64 bytes, signature 29,792 bytes. Section 6.2 gives the reason for 256s over 256f. Whether the SHA2 or the SHAKE variant is used is open item O3. | first block |
| R13 | **The transaction envelope keeps its three fields.** `signature_algorithm_id` stays inside the signed text and must be on the account list. `algorithm_id` must equal it. The key and the signature must have the exact lengths of the named scheme. Anything else is refused with the codes of R2, or with `bad_public_key` or `bad_signature`. A rotation (R20) carries a second authorization with the same three fields. | first block |
| R14 | **An address commits to the scheme.** `address = "pf" + hex(first L bytes of H("postfiat.address.v2" ‖ 0x00 ‖ scheme_id ‖ 0x00 ‖ public_key))`. The same key bytes under two schemes give two addresses. A first spend whose scheme and key do not derive `from` is refused with `sender_mismatch`. `L` is open item O1 (32 recommended by the milestone page). `H` is open item O2. | first block |
| R15 | **The signed text names the scheme, and the scheme's own context string separates the purpose.** ML-DSA-87 is used in pure mode with a context, as today. SLH-DSA is used in pure mode with the same context strings. Neither pre-hash mode is used. | first block |
| R16 | **One verification function takes the scheme as an argument.** No call site names a scheme. An identifier that is unknown, or not allowed for the role, verifies as false. | first block |
| R17 | **The fee counts size and verification cost.** Size is charged as in R6, with `weight` counted in the same way. A per-scheme verification charge is added; its value for each scheme is written in the parameters file. The values are open item O6. | first block; values governed |
| R18 | **Validators sign once, with ML-DSA-87.** This is proposed, and open item O10 can change it. All members of a committee use the same scheme. The committee root covers each member's scheme identifier. A validator changes its key through the governed registry update; the new key's scheme must be on the validator list. A vote signed with both schemes is not part of this design (Section 8.4). | first block |
| R19 | **An account may register a fallback key.** The registration stores a hash of an SLH-DSA public key on the account and is signed by the current key. It reveals no SLH-DSA key and no SLH-DSA signature. | first block |
| R20 | **An account can change its key and scheme without moving funds.** A rotation transaction names the new scheme and key and carries two authorizations over the same signed text: one by the current key, one by the new key. The address does not change. From then on the account record, not the address hash, decides which key may spend. This reverses today's order (R4): an account with a key on record is checked against the record first, and a spend with any other scheme or key is refused with `sender_key_mismatch`. The `sender_mismatch` check of R14 applies only to an account with no key on record. | first block |
| R21 | **Governance can retire a scheme for accounts.** An amendment, authorized by the validators under their own scheme, sets a future height. From that height the retired scheme no longer authorizes an account transaction. An account with a fallback key is then controlled by the SLH-DSA key that matches the stored hash. An account with no fallback key is frozen until a rule for it is decided (open item O5). The rule is sound only while the validators' own signatures are unforgeable. | governed |
| R22 | **With one scheme allowed, nothing changes.** Any multi-scheme code merged before the reset must, with the allowed list set to `ML-DSA-65` and the version 1 address, produce the same signed bytes, transaction ids, addresses, receipts and state roots as today. Three things stay switched off in that mode, because each would change a receipt or a root: the scheme identifier stored on the account (Section 7.1, item 5), the exact-length check of R13 with its codes, and the record-first check order of R20. | current chain |

### 2.3 Rule-to-evidence table

| Rule | Rust function | Rust test | Lean theorem |
| --- | --- | --- | --- |
| R1 | `ml_dsa_65_verify_with_context`, `public_key_array`, `signature_array` (`crates/crypto_provider/src/lib.rs`) | `ml_dsa_65_signs_and_verifies`; `accelerated_verify_matches_fips204_0_4_6_on_valid_and_negative_cases` (a key or a signature one byte short is refused) | none |
| R2 | `execute_transfer_checked`, `execute_payment_v2_checked` and five more sites in `crates/execution/src/entrypoints.rs`; `prepare_atomic_swap_owner` | `transfer_rejects_wrong_signed_domain_fields` asserts `signature_algorithm_mismatch`. **No test asserts `unsupported_signature_algorithm`** (open item O9) | none |
| R3 | `address_from_public_key` | `derived_addresses_are_canonical_and_round_trip_through_the_checksum`, `published_vectors_match_the_implementation` (`address.rs`) | none for derivation. `checksum_roundtrip_accepted` and four more cover parsing only |
| R4 | `execute_transfer_checked` (the `sender_mismatch` branch, then the `sender_key_mismatch` branch) | `post_activation_authentication_sequence_and_fee_failures_are_never_charged` asserts both: a transfer signed with another key gets `sender_mismatch`; a valid transfer against an account whose stored key was replaced in the test gets `sender_key_mismatch` | none |
| R5 | `ml_dsa_65_sign_with_context`, `UnsignedTransfer::signing_bytes` | `ml_dsa_65_signs_and_verifies` (a signature made under one context fails under another); `scripts/test-crypto-callsite-policy` freezes every use of the default context | `signature_contexts_pairwise_distinct`, for 4 of the 59 context strings |
| R6 | `transfer_weight_bytes`, `minimum_transfer_fee`, `SignedTransfer::validate` | `transfer_charges_state_expansion_fee_only_for_new_recipient_accounts`; `signed_transfer_validation_rejects_malformed_or_oversized_hex` | none |
| R7 | `CobaltSignatureCommittee::from_registry_entries` (`crates/consensus_cobalt/src/core_types.rs`), `validate_signature_shape` and `verify_signature` (`crates/ordering_fast/src/consensus_v2.rs`), `validate_transport_envelope_auth`, `bft_quorum_threshold` | `cobalt_committee_builds_from_registry_entries` (a record that says `ed25519` is refused). No test feeds `validate_signature_shape` another identifier (O9) | none |
| R8 | `verify_owned_certificate`, `verify_owned_unwrap_certificate`, `validate_owned_transfer_admission` (`crates/execution/src/owned_transfer.rs`); the binary decoder in `crates/node/src/fastpay_rpc_v2.rs`; `owned_sign` (`crates/node/src/consensus_artifacts.rs`) | `transfer_certificate_bounds_and_unknown_voters_reject_before_mutation`; `fastpay_v2_decoder_rejects_bad_version_oversized_and_fuzz_inputs` | none |
| R9 | `prepared_ml_dsa_65_verify`, `ml_dsa_65_verify_with_context_reference` | `accelerated_verify_matches_reference_under_deterministic_mutation_fuzz`, `prepared_key_cache_has_deterministic_fifo_capacity` | `preparedVerify_eq_reference`, `prepareKey_preserves_sound` |
| R10 to R22 | proposed, not implemented | proposed, not implemented | proposed, not implemented |

## 3. How a signature is checked today

A transfer goes through these checks in `execute_transfer_checked`, in this order. Each failure ends with the receipt code shown. Checks that do not concern the signature (namespace, kind, amount, balance, sequence) are left out.

0. `SignedTransfer::validate` fails: `bad_transfer_envelope`. This refuses a key or a signature that is empty, of odd length, uppercase, not hex, or over the caps of R6.
1. `signature_algorithm_id` is not `ML-DSA-65`: `unsupported_signature_algorithm`.
2. `algorithm_id` differs from it: `signature_algorithm_mismatch`.
3. The fee is under the minimum of R6: `fee_too_low`.
4. The key or the signature does not decode from hex: `bad_public_key`, `bad_signature`. This is a second decode; an envelope that passed step 0 does not fail here.
5. The key does not hash to `from`: `sender_mismatch`. A key of the wrong length stops here, and so does any key other than the account's own.
6. `ml_dsa_65_verify` returns false: `bad_signature`. A signature of the wrong length ends here.
7. The account holds a stored key that differs from the presented key: `sender_key_mismatch`. Because of step 5 this needs two keys that hash to one address, or a stored key that is not the one the address was derived from.

**Worked example.** A transfer on a chain named `postfiat-wan-devnet-2` has 417 bytes of signed text when the protocol version has one digit, the amount seven, the fee two and the sequence one. The envelope adds 9 characters of `algorithm_id`, 3,904 of key and 6,618 of signature. `weight = 10,948`, so the minimum fee is `ceil(10,948 / 512) = 22` atoms.

## 4. Where the code assumes ML-DSA-65

693 tracked text files name ML-DSA-65 at the named commit (the command is in Section 13); 99 are in `crates/node/src` and 36 in `crates/execution/src`. No file outside `third_party/fips204` and the documents names ML-DSA-87, SLH-DSA or Falcon. The table lists each kind of assumption and where it lives.

| Assumption | Where | Detail |
| --- | --- | --- |
| The library | `Cargo.toml`, `third_party/fips204` | Workspace dependency on the vendored `fips204` 0.4.6 with default features. The crate also builds ML-DSA-44 and ML-DSA-87, with NIST ACVP vectors for all three (`third_party/fips204/tests/nist_vectors/`). Only the module `ml_dsa_65` is called |
| Lengths from the library | `crates/crypto_provider/src/lib.rs` | `ML_DSA_65_PUBLIC_KEY_BYTES` (1,952), `ML_DSA_65_SIGNATURE_BYTES` (3,309), private key 4,032 |
| Lengths written as numbers | `crates/ordering_fast/src/consensus_v2.rs` (`validate_hex_len(…, 1952)`, twice), `crates/node/src/fastpay_rpc_v2.rs` (`ML_DSA_65_PUBKEY_BYTES`, `ML_DSA_65_SIG_BYTES`), `crates/types/src/pq_payment.rs` (`PUBLIC_KEY_BYTES`, `SIGNATURE_BYTES`, and offsets built from them: 7,548 and 14,170), `crates/types/src/genesis_registry.rs` (`GENESIS_MLDSA65_PUBLIC_KEY_LEN`), `wallet-proxy/message-protocol.js`, `python/postfiat_rpc/genesis_registry.py`, `tools/tasknode-validator-binding/registry.py` (3,904 and 6,618 hex characters), `proto/postfiat/message/v1/message.proto` (comments) | A second scheme needs each of these to take its length from the scheme |
| Size caps | `crates/types/src/core_chain.rs` | `MAX_TRANSFER_PUBLIC_KEY_HEX_LEN = 4096`, `MAX_TRANSFER_SIGNATURE_HEX_LEN = 8192`. An ML-DSA-87 key is 5,184 hex characters and its signature 9,254. **Neither fits today's caps** |
| Address | `crates/crypto_provider/src/address.rs`, `address_from_public_key` | R3. The function hashes any bytes; it does not check the key length |
| Signing contexts | 59 distinct context strings in constants whose name contains `CONTEXT`, across `crates/`, `programs/` and `tools/`; 57 start with `postfiat-l1-v2/` (the command is in Section 13) | 4 are in `crypto_provider`; the rest sit beside their callers. None depends on the scheme |
| Check of the scheme name | `ML_DSA_65_ALGORITHM` compared in `crates/execution/src/entrypoints.rs`, `rejected_fee_claim.rs`, `owned_transfer.rs`; `crates/ordering_fast/src/consensus_v2.rs`; `crates/consensus_cobalt/src/core_types.rs`; `crates/bridge/src/lib.rs` (`validate_witness_attestation`); `crates/pfusdc_proofs/src/lib.rs`; `crates/node/src/` (`consensus_artifacts.rs`, `cobalt_handoff.rs`, `validator_signer.rs`, `transport_protocol.rs`, `storage_commit.rs`, `release_upgrade.rs`, `validator_receipt.rs`, `pfusdc_tier4.rs`, `governance.rs`, `lifecycle_checkpoint.rs`, `ethereum_checkpoint_signing.rs`, `validator_uptime.rs`, `fastswap_control_signing.rs`, `batch_snapshot.rs`, `cobalt_shadow.rs`, `external_lane_checkpoint_source.rs`, `fastpay_committee_prepare.rs`, `pftl_swap_service.rs`) | Each is an equality test followed by a direct call to an `ml_dsa_65_*` function. There is no dispatch |
| Fees | `crates/execution/src/fees_offer_planning.rs`; constants in `crates/execution/src/entrypoints.rs` | R6. `TRANSFER_FEE_BYTE_QUANTUM = 512`, `TRANSFER_FEE_PER_QUANTUM = 1`. Fast payments have their own byte fee (`fastpay_minimum_fee_atoms`) |
| Validator keys | `ValidatorRegistryRecord`, `ValidatorKeyRecord` (`crates/node/src/node_types_snapshot_deployment.rs`), `ValidatorRegistryEntry` (`crates/types/src/shielded_bridge_governance.rs`) | Each record has `algorithm_id`. The registry root (`postfiat.validator_registry.root.v1`) hashes it. The consensus committee root in `ConsensusV2ValidatorSet::try_new` hashes the validator count, the quorum and each id and key; it does not hash the scheme |
| Consensus votes | `ConsensusV2Signature` (`crates/types/src/consensus_v2_types.rs`) | Fields `algorithm_id`, `signer`, `public_key_hex`, `signature_hex`. The key is repeated in every vote |
| Fast payments | `OwnedTransferCertificate`, `OwnedTransferVote` (`crates/types/src/account_owned_asset_types.rs`) | No scheme field. Owned objects are keyed by the owner's public key in hex, not by address. Frame cap `MAX_FASTPAY_V2_FRAME_BYTES = 65,536`; the binary decoder accepts at most 16 votes |
| Verifiers inside SP1 proofs | `programs/pfusdc-egress`, `programs/pft-lane-export`, `programs/pftl-uniswap-receipt`, all through `verify_pftl_finality_segment_v1` (`crates/pfusdc_proofs/src/lib.rs`); `verify_registry_update_authorizations` in the same file | They check validator votes and committee changes. `consensus_committee` refuses a record that is not `ML-DSA-65`. All three enable `mldsa-guest-acceleration` |
| Reserve proof checkpoints | `tools/nav-reserve-proof/crates/reserve-proof-types/src/bft_checkpoint.rs`, `evm_checkpoint.rs` | Committee votes checked with exact ML-DSA-65 lengths |
| Bridge certificates | `verify_ethereum_checkpoint_certificate` (`crates/bridge/src/ethereum_checkpoint.rs`), `validate_witness_attestation` (`crates/bridge/src/lib.rs`) | Committee votes and witness attestations |
| Uptime observers | `crates/node/src/validator_uptime.rs` | Observer keys and attestation signatures are ML-DSA-65, with exact lengths |
| Release and snapshot signing | `crates/node/src/release_upgrade.rs`, `crates/node/src/lifecycle_queries.rs` | Release manifests, snapshot and deployment manifests |
| Wallet key derivation | `derive_wallet_seed` (`crates/rpc_sdk/src/wallet_sdk.rs`) | The scheme name is an input of the derivation. The same backup seed gives an unrelated key under another scheme |
| Post-quantum private payments | `crates/types/src/pq_payment.rs`, `tools/pft-binius-shielded-pq/` | Two 1,952-byte keys and two 3,309-byte signatures at fixed offsets; the proof hashes a 1,952-byte key |

One part is already in place: R2 and R7 show that transactions, votes and registry records carry a field for the scheme. What is missing is a second accepted value, a function that dispatches on it, lengths that follow it, and an address that commits to it.

## 5. Why this is on the table now

- **30 November 2026.** Anthropic published four papers on lattice problems, found by an AI model, with Lean proofs ([repository](https://github.com/anthropics/formal-math/tree/main/lattices)). The first gives a quantum algorithm that solves some module-lattice problems, including versions of Module-LWE, in quasi-polynomial time. The repository says: "The results are asymptotic, and the algorithms are not practical for the parameter sets of ML-KEM and ML-DSA."
- **The same day**, the Cryptography Incident Review Group published an [assessment](https://cirg.org/statements/1/). It calls the scale of the attack "galactic": "even (say) 2^1000 quantum operations would be far below its cost for the smallest parameter sets (ML-KEM-512 and ML-DSA-44)". It says the attack "falls far short of compromising the current NIST standards", that it is "reasonable to expect that the attack will be improved in the near future", and it recommends that adopters "choose the highest security level each application can support", use "hybrids that combine schemes based on different mathematical foundations", and design "agile systems so that individual schemes can be replaced quickly". [SecurityWeek](https://www.securityweek.com/amid-encryption-rumors-anthropic-reveals-ai-found-attack-on-pqc/) reported both on 1 December.
- **2 December 2026.** NSA [advised](https://www.nsa.gov/Press-Room/Press-Releases-Statements/Press-Release-View/Article/4662430/nsa-advises-immediate-transition-to-post-quantum-cryptography-to-protect-nation/) owners, operators and vendors of National Security Systems "to immediately accelerate the transition to post-quantum cryptography". It tells owners and operators to "prioritize implementation of Commercial National Security Algorithm Suite 2.0", and organizations to "ensure systems support cryptographic agility". The release does not name a company or an algorithm. CNSA 2.0 itself lists ML-DSA-87 for signatures and ML-KEM-1024 for key establishment, and requires its algorithms in new acquisitions from 1 January 2027 (NSA's CNSA 2.0 FAQ, version 2.2, October 2026).

**What this means for the chain.** Nobody can forge an ML-DSA-65 signature with the new algorithm. What changed is that the whole signature surface of the chain rests on one family, structured lattices, and that family now has a known asymptotic weakness. Two things follow, and both match the published advice: move to the highest parameter set (ML-DSA-87), and have a second scheme from a different family that an account can use from the first block (SLH-DSA). The second step covers accounts. Consensus stays on one family under this proposal; Section 1.1 states that limit and open item O10 holds the decision that would lift it.

## 6. The schemes

### 6.1 Comparison

Sizes are in bytes, from FIPS 204, FIPS 205, the Falcon submission, RFC 8554 and RFC 8391. Verify time is relative to ML-DSA-65, from one published benchmark set (PQShield signature tables, Intel Xeon 6975P-C, read 2 December 2026); it is a guide, not a measurement of this code. That set times the SHAKE variants of SLH-DSA only; no SHA2 timing is given here. The LMS public key of 56 bytes includes its two 4-byte type codes; the XMSS public key of 64 bytes leaves out its 4-byte identifier.

| Scheme | Family | NIST category | Public key | Signature | Private key | Verify time | In CNSA 2.0 | Role here |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ML-DSA-65 | module lattice | 3 | 1,952 | 3,309 | 4,032 | 1.0 (33.5 µs) | no | today; replacement at the reset is proposed |
| **ML-DSA-87** | module lattice | 5 | 2,592 | 4,627 | 4,896 | 1.55 (52.0 µs) | **yes** | **default (decided)** |
| FN-DSA / Falcon-512 | NTRU lattice | 1 | 897 | 666 | 1,281 | 0.40 | no | considered, not proposed |
| FN-DSA / Falcon-1024 | NTRU lattice | 5 | 1,793 | 1,280 | 2,305 | 0.70 | no | considered, not proposed |
| SLH-DSA-128s | hash | 1 | 32 | 7,856 | 64 | 17 | no | below category 5 |
| SLH-DSA-128f | hash | 1 | 32 | 17,088 | 64 | 47 | no | below category 5 |
| SLH-DSA-192s | hash | 3 | 48 | 16,224 | 96 | 25 | no | below category 5 |
| SLH-DSA-192f | hash | 3 | 48 | 35,664 | 96 | 69 | no | below category 5 |
| **SLH-DSA-256s** | hash | 5 | 64 | 29,792 | 128 | 37 (1.25 ms) | no | **proposed parameter set for the second scheme** (SLH-DSA for accounts is decided) |
| SLH-DSA-256f | hash | 5 | 64 | 49,856 | 128 | 74 (2.49 ms) | no | not proposed (Section 6.2) |
| LMS (SHA-256, height 10, W = 8) | hash, stateful | not assigned | 56 | 1,452 | implementation-defined | not compared | yes, for firmware and software signing | not used |
| XMSS-SHA2_10_256 | hash, stateful | not assigned | 64 | 2,500 | implementation-defined | not compared | yes, for firmware and software signing | not used |

**Why FN-DSA is not proposed.** It is a lattice scheme, so it does not remove the single-family dependency. Its signatures are small, but signing needs floating-point Gaussian sampling that is hard to make constant-time. NSA's FAQ says FN-DSA "seems more susceptible to implementation errors that may affect security" and that NSA "does not anticipate adding FN-DSA to CNSA 2.0". The same FAQ, in October 2026, describes FN-DSA as not yet available as a standard.

**Why stateful hash-based schemes fit firmware and not accounts.** An LMS or XMSS private key is a set of one-time keys. Each signature uses the next one, and the signer must record that before the signature leaves. Using one index twice lets an attacker forge. A firmware signer is one device with one counter and few signatures. An account is the opposite: a wallet restored from a backup, the same seed on two devices, or a validator restarted from a snapshot all return to an old counter. A key also runs out: 1,024 signatures at height 10. That is why CNSA 2.0 approves LMS and XMSS for firmware and software signing only. ML-DSA-87 is proposed for release signing here; the same FAQ says "Validated ML-DSA is approved for all signing use cases".

### 6.2 SLH-DSA: why 256s is proposed

Both 256s and 256f are category 5 and have 64-byte keys. They differ in three numbers. The two times are for the SHAKE variants.

| | 256s | 256f |
| --- | --- | --- |
| Signature | 29,792 bytes | 49,856 bytes |
| Verify time | 1.25 ms | 2.49 ms |
| Sign time | 0.92 s | 0.095 s |

Every validator stores and verifies each signature. Only the signer waits for signing. The accounts meant to use SLH-DSA sign rarely: a treasury, an issuer. So 256s is proposed: 20,064 fewer bytes per signature and half the verification time, for a signing time of about one second. A signature is 6.4 times the size of an ML-DSA-87 signature and takes about 24 times as long to verify. An SLH-DSA key is limited to 2^64 signatures by the standard, which no account reaches.

### 6.3 What "CNSA 2.0" covers here, and what it does not

CNSA 2.0 approves, for all classification levels: ML-DSA-87 (FIPS 204) for signatures, ML-KEM-1024 (FIPS 203) for key establishment, AES-256, SHA-384 or SHA-512, and LMS or XMSS for firmware and software signing (CNSA 2.0 FAQ, version 2.2).

| Item | Status against CNSA 2.0 |
| --- | --- |
| Default signatures on the new chain: ML-DSA-87, pure mode with a context string | On the list. The pre-hash mode, HashML-DSA, is not allowed by CNSA 2.0, and the chain does not use it |
| SLH-DSA for accounts that choose it | **Not on the list.** The FAQ says SLH-DSA "is not part of CNSA and is not approved for any use in NSS". It is a NIST standard (FIPS 205) from a different family, decided on so that accounts have a scheme outside the lattice family. An account that must stay within CNSA 2.0 uses ML-DSA-87 |
| The hash in addresses, transaction ids, state roots and signed digests: SHA3-384 (`hash_bytes`) | **Not on the list.** The FAQ says neither SHA-3 nor SHAKE is approved "as a general-purpose hash algorithm"; SHA-384 and SHA-512 are. SHAKE inside ML-DSA is allowed because FIPS 204 prescribes it. Moving the chain's hash to SHA-384 changes every id and root and is possible only at the reset (open item O2) |
| The proposed validator link (#370): ML-KEM-768 with X25519, SHA-256, ChaCha20-Poly1305 | Not at the CNSA 2.0 level. It would need ML-KEM-1024, SHA-384 and AES-256. The FAQ accepts a hybrid only where NSA has named one |
| The implementation | The vendored `fips204` passes the NIST ACVP vectors in the tree. This repository holds no CAVP or CMVP validation for it |
| Everything in Section 1.2 | Outside CNSA 2.0 |

## 7. The new chain

### 7.1 What the first block fixes

1. **The allowed-schemes list (R10).** One list per role, inside the signed parameters file of milestone decision 3. A node refuses to start on a parameters file that names a scheme its build does not implement.
2. **Identifiers.** The existing string field is the identifier everywhere: `ML-DSA-87`, and the FIPS 205 name of the SLH-DSA set. No numeric code is added.
3. **Exact lengths (R13).** 2,592 and 4,627 bytes for ML-DSA-87; 64 and 29,792 for SLH-DSA-256s. The two size caps of R6 are replaced by the exact length of the named scheme.
4. **The address (R14).** Version 2 puts the scheme identifier into the hash. An identifier never contains a zero byte, so the two zero separators make the input unambiguous. At `L = 32` an address is `pf` and 64 hex characters. The mixed-case checksum of `address.rs` carries over: SHA3-256 gives exactly 64 nibbles.
5. **The account record.** It stores the scheme identifier beside the key, and an optional fallback hash (R19). R4 becomes: bound to the first scheme and key that spend, until a rotation (R20).
6. **Dispatch (R16).** `crypto_provider` exposes one `verify(scheme, key, message, signature, context)` and one `sign`. The `ml_dsa_65_*` names are removed from call sites. The scheme-name checks of Section 4 become one lookup in the allowed list for the role.
7. **The committee root (R18).** It hashes each validator's scheme identifier with its key. Today the consensus committee root does not hash it.
8. **Fallback registration (R19)** and **rotation (R20)** exist as transaction types from block 1.
9. **Fast payments.** An owned object is keyed by its owner's public key, as today, and that key is ML-DSA-87. An account that signs with SLH-DSA cannot authorize a fast payment. Rotating an account key does not touch owned objects; they move to a new key by an ordinary owned transfer.

### 7.2 What governance may change afterwards

- **Add a scheme to a role's list**, at a future height. Every validator and wallet must run a release that implements it first; an old node forks at the first signature it cannot check.
- **Retire a scheme for accounts (R21)**, at a future height, with notice.
- **Change a validator's key (R18)**, through the validator-registry update that exists today (`docs/runbooks/validator-emergency-key-rotation.md`). Today the replacement is always ML-DSA-65. On the new chain the validator list holds one scheme, so the update can move a validator between two ML-DSA-87 keys and nowhere else. A switch to another family can be built and tested only after open item O10 puts a second scheme on that list.
- **Change the verification charges of R17.**

Governance cannot change the address format, the hash, or the envelope. Those need another reset.

### 7.3 Rotation and fallback

- **Rotation (R20)** is for a key that still works. The signed text binds the chain, the account, the old scheme and key, the new scheme and key, the sequence and the fee. It carries two authorizations, as an atomic swap already does (`authorization_0`, `authorization_1`): the current key proves consent, the new key proves possession. The address stays, so nothing moves. The account record then holds the new scheme and key.
- **Which check applies.** An account with no key on record is checked by hash: the scheme and key must derive `from`, or the spend is refused with `sender_mismatch`. An account with a key on record is checked against the record, and the hash is not consulted. So a rotated account keeps its address although its current key no longer hashes to it.
- **Fallback (R19, R21)** is for a scheme that is weakening. A rotation signed by a broken scheme proves nothing, so the fallback key must be on record before that day. Registration stores only a hash of the SLH-DSA key. When governance retires the scheme, the first transaction of the account reveals the SLH-DSA key, which must match the stored hash, and is signed by it.
- **What the fallback does not do.** The retirement is an amendment that validators sign with ML-DSA-87. It must take effect while those signatures are still unforgeable. It does not help after a break that comes without warning, and it does not move validators, governance or fast payments to another family.
- **Old keys.** After a rotation the old key authorizes nothing. Signatures already in blocks stay valid as history: replay checks each block under the rules of its height.
- **An account that has never spent** has published no key. Its address is a hash of a scheme and a key. Its first spend must use that scheme and that key; any other pair hashes to a different address and is refused with `sender_mismatch`.

### 7.4 What is worth doing on the current chain before the reset

No rule in Part B is activated on the current chain, and no activation height is proposed for it. Three pieces of work can land early because they change no behaviour:

1. The dispatch function of R16 with only `ML-DSA-65` allowed, proven by R22: replay the archived chain and compare every state root.
2. The missing tests of open item O9.
3. Known-answer tests for ML-DSA-87 through `crypto_provider`, and a first SLH-DSA implementation behind a feature that no release enables.

## 8. Cost of moving from ML-DSA-65 to ML-DSA-87

### 8.1 Per signature

| | ML-DSA-65 | ML-DSA-87 | Change | SLH-DSA-256s |
| --- | --- | --- | --- | --- |
| Public key + signature, bytes | 5,261 | 7,219 | +1,958 (+37%) | 29,856 |
| The same in hex, as carried today | 10,522 | 14,438 | +3,916 | 59,712 |
| Signature alone, bytes | 3,309 | 4,627 | +1,318 (+40%) | 29,792 |
| Transfer `weight` (signed text of 417 bytes; 425 with the 17-character name `SLH-DSA-SHA2-256s`) | 10,948 | 14,864 | | 60,154 |
| Minimum transfer fee by R6, atoms | 22 | 30 | +8 | 118 |

A transaction carries the key every time, so the first row is the cost per transaction. A consensus vote also carries the key, so it is the cost per validator vote as well.

### 8.2 Per commit

A commit holds one proposal and two quorum certificates. With `v` votes in each certificate it carries `1 + 2v` signatures, each with its key. `v` is at least `q` and at most `n`.

| `n` | `q` | Signatures, `v = q` to `v = n` | ML-DSA-65, bytes | ML-DSA-87, bytes | Added |
| --- | --- | --- | --- | --- | --- |
| 6 | 5 | 11 to 13 | 57,871 to 68,393 | 79,409 to 93,847 | 21,538 to 25,454 |
| 12 | 9 | 19 to 25 | 99,959 to 131,525 | 137,161 to 180,475 | 37,202 to 48,950 |
| 30 | 21 | 43 to 61 | 226,223 to 320,921 | 310,417 to 440,359 | 84,194 to 119,438 |

These are raw bytes of keys and signatures. Blocks are stored as JSON with hex, which doubles them. A commit after a view change also carries earlier certificates. The milestone pages measure about 0.5 to 0.95 MB of disk per block on the six-validator chain and note that most of a block is signatures; that figure includes more than one commit and is not derived here. Whatever share of a block is ML-DSA keys and signatures grows by 37%.

Leaving the key out of each vote would cut a vote from 7,219 to 4,627 bytes, because the registry already holds the key. That is a format change the reset allows; it is open item O7.

### 8.3 Fast payments

A fast payment certificate holds the owner's key and signature and one signature per voting validator: `5,261 + 3,309·v` bytes today, `7,219 + 4,627·v` with ML-DSA-87. With five votes that is 21,806 against 30,354 bytes. The RPC frame is capped at 65,536 bytes and the binary decoder accepts at most 16 votes. Ignoring the order itself, 18 ML-DSA-65 votes would fit by bytes, so today the vote count binds at 16. With ML-DSA-87 the frame binds first, at 12 votes. A fast payment committee above 12 signers needs a larger frame (open item O8).

### 8.4 Signing every vote with both schemes: not proposed

One vote with an ML-DSA-87 signature and an SLH-DSA-256s signature, each with its key, is 37,075 bytes against 7,219: 5.1 times. A commit at `n = 30` with 43 signatures is 1,594,225 bytes against 310,417, and twice that in hex: 3.19 MB, where one transport frame is limited to 4,194,304 bytes (`MAX_NODE_TRANSPORT_FRAME_BYTES`). With all 30 votes in each certificate it is 4.52 MB in hex. Each vote would also take about 25 times as long to verify, by the SHAKE timing. This spec proposes one scheme per validator. Nothing here is decided, and the price of the proposal is the first limit of Section 1.1.

### 8.5 Verification time

Two published figures for ML-DSA-87 against ML-DSA-65: 1.55 times (52.0 µs against 33.5 µs, PQShield tables) and 1.30 times (36.5 µs against 28.0 µs, the vendored crate's own benchmark on an Intel i7-7700K, with the key already parsed). A commit with 61 signatures takes about 3 ms to verify at 52 µs each. An SLH-DSA-256s signature takes about 1.25 ms in the SHAKE variant: 24 times an ML-DSA-87 signature. Under R6 alone it would pay 118 quanta against 30, about 4 times. R17 adds a verification charge so that the fee follows both.

## 9. Impact on the verifiers inside SP1 proofs

- **Three guest programs change:** `pfusdc-egress`, `pft-lane-export` and `pftl-uniswap-receipt`. They verify validator votes only, so they need ML-DSA-87 and never SLH-DSA (R18). The reserve proof checkpoints change in the same way.
- **Every program identity changes.** A new verifier means a new ELF and a new SP1 verifying key for each guest. Each contract or governed record that pins a verifying key must be updated at the reset.
- **Cost per signature, estimated.** The earlier spec measured 1,486,377 cycles for one unaccelerated ML-DSA-65 verification, split by step. Scaling each step by the FIPS 204 dimensions (matrix 6×5 to 8×7; vectors 6 to 8; key and signature bytes) gives about 2.2 to 2.4 million cycles for ML-DSA-87: 1.5 to 1.6 times. This is an estimate. Nobody has run it.
- **The prepared-key cache still applies.** The step that grows most, expanding the matrix (1.87 times), is done once per key. The two arithmetic changes in the vendored crate were argued for every standard parameter set (`L ≤ 7`). The cache holds 64 keys; each prepared ML-DSA-87 key holds 56 polynomials against 30.
- **Witness size.** A proof over 26 blocks contained 468 signature checks. Their keys and signatures are input to the guest: 2.46 MB of raw bytes today, 3.38 MB with ML-DSA-87.
- **Post-quantum private payments** have fixed offsets for two 1,952-byte keys and two 3,309-byte signatures, and a circuit that hashes a 1,952-byte key (`crates/types/src/pq_payment.rs`). Their wire format and circuit must be cut again for 2,592 and 4,627 bytes. This is open item O4.

## 10. What the Lean package establishes

`formal/lean/crypto-provider` pins 21 theorems, counting helper lemmas. These matter here.

- **`signature_contexts_pairwise_distinct`**: the four context strings in `crypto_provider` differ from each other. The other 55 are not in the model.
- **`preparedVerify_eq_reference`** and **`prepareKey_preserves_sound`**: the prepared-key cache returns what the reference verifier returns, for an abstract verifier. They hold for any parameter set, since the model does not look inside the key.
- **The address theorems** cover parsing and the checksum of a 40-character address. They do not cover derivation, and they say nothing about a 64-character address.

| # | Difference between model and code | Consequence |
| --- | --- | --- |
| L1 | Nothing ties the model to the Rust mechanically. | A Rust change does not change the model. |
| L2 | The model has no notion of a scheme, an allowed list or a dispatch. | No theorem covers R10 to R22. |
| L3 | FIPS 204 and FIPS 205 arithmetic is not modelled. | Correctness of verification rests on the ACVP vectors and the differential tests. |
| L4 | Address derivation and its hash are not modelled. | R3 and R14 rest on Rust tests. |

## 11. Open items

| # | Item | Severity | Whose decision |
| --- | --- | --- | --- |
| O1 | Address length `L` in R14. The milestone page recommends 32 bytes. 20 bytes gives 80 bits against a quantum search, below category 5. | high | founder (milestone decision 2) |
| O2 | The chain's general-purpose hash: keep SHA3-384, or move to SHA-384 so that the hash is on the CNSA 2.0 list. Possible only at the reset. | high | founder |
| O3 | SLH-DSA-256s with SHA2 or with SHAKE. Sizes are equal. Neither variant brings SLH-DSA inside CNSA 2.0. The SHA2 variant at categories 3 and 5 uses SHA-512 for `H_msg`, `PRF_msg`, `H` and `T_l`, and SHA-256 for `F` and `PRF` (FIPS 205, Section 11.2.2); of those two, only SHA-512 is on the CNSA 2.0 hash list. The SHAKE variant reuses the Keccak code already in the tree and in the SP1 guests, and is the one the timings in this spec measure. | medium | founder |
| O4 | Post-quantum private payments: move their spend authorization to ML-DSA-87 at the reset, with a new wire format and circuit, or keep ML-DSA-65 there as a stated exception. | high | founder |
| O5 | R21: what happens to an account with no fallback key when its scheme is retired, who may propose a retirement, and the notice period. | high | founder |
| O6 | The verification charges of R17. They need a measurement of both schemes on validator hardware. | medium | engineering, then governance |
| O7 | Encoding at the reset: whether a vote carries the signer's key (Section 8.2), and whether keys and signatures stay hex inside JSON, which doubles them. | medium | engineering |
| O8 | The fast payment frame cap against committee size (Section 8.3). | medium | engineering |
| O9 | Missing tests today: no test asserts `unsupported_signature_algorithm`; no test feeds `validate_signature_shape` a foreign identifier; `address_from_public_key` accepts a key of any length. | low | engineering |
| O10 | Whether validators, governance and release signing get a non-lattice path. R10 and R18 propose that they do not; the milestone page [Network P0s](https://github.com/postfiatorg/postfiatl1v2/blob/docs/big-milestone/big_milestone/pillars/12-network-p0s.md) recommends not building hash-based validator votes now and making the vote format name its scheme. The alternative: SLH-DSA on the validator list, with fallback hashes registered in advance as in R19. Without it the first limit of Section 1.1 stands. With SLH-DSA-256s votes a commit carries 328,416 bytes of keys and signatures at `n = 6`, 567,264 at `n = 12` and 1,283,808 at `n = 30`, at `v = q`. | high | founder |
| O11 | No SLH-DSA implementation is in the tree. One must be chosen, vendored and tested against the NIST vectors. | high | engineering |
| O12 | The proposed validator link (#370) uses ML-KEM-768. Whether it moves to ML-KEM-1024 before it merges. | medium | founder |
| O13 | No Lean model of dispatch, the allowed list or rotation (L2). | medium | engineering |
| O14 | A compact vote format, proposed with the first-block formats. A validator vote today measures about 11.6 KB (issue #356), because `ConsensusV2Signature` and `BlockCertificateVote` carry the signature and the public key as hex text and repeat the key in every vote. The proposal: a binary signature, the key looked up from the registry, and the scheme named in the vote. It is described on the milestone page Network P0s, linked in O10. It takes in the vote part of O7. | high | engineering |

O1 to O5 and O11 must be closed before the first block is cut: each fixes something that cannot change afterwards. The rules marked "first block" in Section 2.2 are complete only when they are.

## 12. How this spec lines up with the milestone page

| Milestone decision | Outcome | Rules |
| --- | --- | --- |
| 1. A second signature family before the reset | Decided: ML-DSA-87 by default; SLH-DSA as the second scheme, for accounts. Proposed here, not decided: the 256s set; validators, governance, fast payments, release signing and observers on ML-DSA-87 only; no vote signed with both. The page's "tested way to switch" for validators exists between ML-DSA-87 keys only, until O10 is decided | R10, R11, R12, R18, R19, R20, R21 |
| 2. Address length | Open (O1). The scheme is folded into the address either way | R14 |
| 3. One place for the first block's settings | The allowed schemes and the address version are fields of that file | R10, R17 |

Lines of `11-before-the-reset.md` that this outcome changes: decision 1 (lines 9 to 12); row 5 of "One screen" (line 71); the table "Where we stand" and "The gap" in section 5 (lines 190 to 198); items 1 and 4 of "Before the reset" in section 5 (lines 202 and 205), where "3.3 KB" becomes 4.6 KB and "192-bit class" becomes category 5; the "Signature scheme" row of section 6 (line 225); and item 6 of "What must be true before the reset" (line 251). The page compares ML-DSA-65 with SLH-DSA only; it has no ML-DSA-87 row and no mention of CNSA 2.0.

## 13. How to check this spec

```bash
# Part A
cargo test -p postfiat-crypto-provider                                   # R1, R3, R5
cargo test -p postfiat-crypto-provider --features mldsa-guest-acceleration   # R9
cargo test -p postfiat-execution --lib transfer_rejects_wrong_signed_domain_fields   # R2
cargo test -p postfiat-types --lib signed_transfer_validation_rejects    # R6 caps
cargo test -p postfiat-consensus-cobalt cobalt_committee_builds_from_registry_entries   # R7
scripts/test-crypto-callsite-policy                                      # R5: frozen default-context call sites

# ML-DSA-87 is already in the vendored crate, with NIST vectors
cargo test --manifest-path third_party/fips204/Cargo.toml

# Lean
cd formal/lean/crypto-provider && lake build --wfail
scripts/check-lean-formal-proofs

# Counts quoted in Section 4: 693 files, then 59 context strings (57 with the postfiat-l1-v2/ prefix)
git grep -IlE "ML-DSA-65|ml_dsa_65|MlDsa65|ML_DSA_65|mldsa65|ml-dsa-65" c18af5593 | wc -l
git grep -lE CONTEXT c18af5593 -- 'crates/*.rs' 'programs/*.rs' 'tools/*.rs' | xargs -n1 git show \
  | perl -0777 -ne 'print "$1\n" while /const\s+[A-Z0-9_]*CONTEXT[A-Z0-9_]*\s*:\s*&(?:\[u8\]|str)\s*=\s*b?"(postfiat[^"]*)"/g' \
  | sort -u | wc -l
```

Sources for the numbers: FIPS 204 Table 2 and FIPS 205 Table 2 (the same sizes appear in RFC 9881 and RFC 9909); the Falcon submission at `falcon-sign.info`; RFC 8554 and RFC 8391; NSA, "CNSA Suite 2.0 and Quantum Computing FAQ", version 2.2.

## 14. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-05-14 | The account key-rotation boundary is written: no rotation exists. | `docs/specs/account-key-rotation-boundary.md` |
| 2026-07-16 | The cryptography inventory records that SLH-DSA is not implemented. | `docs/status/OPEN-SOURCE-CRYPTOGRAPHY-INVENTORY-20260716.md` |
| 2026-07-18 | ML-DSA-65 verification is accelerated inside the SP1 egress guest; `fips204` is vendored. | `docs/specs/mldsa-ntt-precompile-spec.md` |
| 2026-11-30 | Anthropic's lattice papers and the review group's assessment are published. | Section 5 |
| 2026-12-01 | The milestone page asks for a second signature family and an address decision before the reset. | `11-before-the-reset.md` |
| 2026-12-02 | NSA advises an immediate transition to post-quantum cryptography. The founder decides: ML-DSA-87 by default, SLH-DSA for accounts. | Section 5 |
| 2026-12-02 | This spec is written. It replaces the acceleration spec as the spec of the `signatures` component; that document stays as a supporting document. | this document, v1 |
