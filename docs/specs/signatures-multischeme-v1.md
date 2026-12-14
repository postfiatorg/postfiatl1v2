# Signature suites and signing authority

## 1. Scope, guarantees and trust boundaries

**Can this key authorize this operation at this height?** The answer depends on three checks. The provider verifies bytes. Genesis and the effective registry select the permitted role. Ledger state determines whether the appointment, sequence and spending authority still hold.

An **everyday key** authorizes routine spending. The **root** appoints it and can replace it. A **lane** is a processing path with its own ordering and signing rules. FastPay is the lane for independently owned coins. Orchard is the shielded pool, whose notes have separate spending keys.

**CODE** means the behavior exists at the cited revision. **LIVE** would require evidence from a running network. **SPEC ONLY** labels designs outside the implementation.

This is a CODE reference for the Rust provider, ordered account transfers, root controls and validator registration. It makes no LIVE claim about a network's genesis, retirement height or build. Use the [transfer specification](transparent-transaction-envelope.md) for fee calculation and receipt handling. A successful signature check alone promises neither execution nor inclusion.

Assume a trusted genesis, authenticated state and block order, independent key custody and correct cryptographic implementations. A malicious submitter can change an algorithm label, replay a previously valid envelope or substitute a context. A compromised everyday key can spend within its authority until state changes. Control of the root can allow an attacker to appoint another key. The address key stays fixed. The current signing root can authorize a replacement while it is still available (§3). A compromised root can also authorize that change.

### Which key can change?

At `4c467cf3f` an account has three distinct key roles. Only the first determines where to send funds.

| Role | What changes | What a replacement cannot do |
| --- | --- | --- |
| Address key | The original SHA2-256s public key remains in the envelope. | Replacing a signer cannot move the account to a new address. |
| Signing root | A countersigned replacement installs another SHA2-256s key for future controls. | The incoming root cannot act alone or change the root algorithm. |
| Everyday key | The root installs one eligible key per epoch with that key's consent. | Scheduling SHAKE cannot install it early or keep ML-DSA-87 valid past retirement. |

**Decision procedure.** Select the operation and profile (§2), reconstruct its signed bytes (§§3–4), authenticate against the state immediately before execution (§5), then apply the operation's own checks. A validator registration uses §6 instead of the account procedure. Never try another suite after a failed verification.

## 2. Provider contract

**S1. Resolve the exact identifier.** `SignatureScheme::from_algorithm_id` compares case-sensitive strings without trimming. `AllowedSchemes::new` refuses an unbuilt member, even as a secondary choice. Its default set contains only ML-DSA-65. `AllowedSchemes::parse` rejects unknown or excluded identifiers with `unsupported_signature_algorithm`.

| Exact ID | Public key | Expanded private key | Signature | Build requirement and role |
| --- | ---: | ---: | ---: | --- |
| `ML-DSA-65` | 1,952 | 4,032 | 3,309 | Always built. Legacy account default |
| `ML-DSA-87` | 2,592 | 4,896 | 4,627 | Always built. Initial everyday key and active profile vote key |
| `SLH-DSA-SHA2-256s` | 64 | 128 | 29,792 | `slh-sha2`. Root, emergency and profile link keys |
| `SLH-DSA-SHAKE-256s` | 64 | 128 | 29,792 | `experimental-slh`. Scheduled everyday successor |

All lengths are raw bytes. The two SLH rows have identical dimensions. A width can select a suite only where the role has already narrowed the candidates to unique widths. For example, `everyday_scheme_for_key_width` considers the everyday pair, excluding the root.

**S2. Verify one tuple.** Given `(scheme, public key, context, message, signature)`, the provider's `verify` checks the following in order. Its errors are distinct from transaction receipt codes.

| Check | Failure |
| --- | --- |
| Scheme compiled | `signature_scheme_not_built` |
| Exact key length, then exact signature length | `invalid_public_key_length`, then `invalid_signature_length` |
| Context at most 255 bytes | `signature_context_too_long` |
| Scheme-specific key decoding and verification | `malformed_key` where decoding returns an error, or `signature_verification_failed` for a false result |

For ML-DSA-87 a 2,592-byte key, 4,626-byte signature and 256-byte context fail first on the signature length. Restoring the missing byte exposes the context error. A 255-byte context reaches cryptographic verification. An SLH public key passes structural validation at 64 bytes. Possession still requires a valid signature.

**S3. Sign the supplied message.** The pure-mode interface takes the context separately. `sign` uses fresh randomness. For ML-DSA, `sign_with_seed` takes 32 bytes of caller-supplied signing randomness. All zeros select deterministic signing. SLH rejects seeded signing with `signing_failed` and uses hedged signing through `sign`. The 32-byte input is neither the expanded private key nor a command to generate one.

For a hardware integration, check support for the exact suite, context and complete message before provisioning. Refuse a device that silently substitutes a digest or drops the context. The provider wraps key material in `Zeroizing` and redacts key-pair debug output. Known-answer tests do not certify device entropy, caller-owned buffers, backup handling or fault resistance.

## 3. From identity to appointment

**S4. Select the account profile from genesis.** Write `||` for concatenation, `00` for one zero byte, `hex` for lowercase hex and `BE32`, `BE64` for unsigned big-endian integers of four and eight bytes. Quoted strings denote UTF-8. K is a raw public key.

- **Legacy.** With no `root_account_hash`, the standard account scheme is ML-DSA-65. The address is `"pf" || hex(SHA3-384("postfiat.address.v1" || 00 || K)[0..20])`. If the ledger stores a public key for the sender, its hex text must equal the supplied key or the transfer fails with `sender_key_mismatch`.
- **Root profile.** Genesis selects C = SHA3-384 or SHA-384. The address is `"pf" || hex(C("postfiat.address.v2" || 00 || "SLH-DSA-SHA2-256s" || 00 || K)[0..32])`. Require the derived sender and any recorded root key to agree. Genesis validation requires `new-devnet-accounts`, a validator profile, an independent governance roster and state commitment v2 from genesis.

The 42- and 66-character signed forms are lowercase. A display checksum capitalizes selected hex letters to catch typing mistakes. It encodes no network identifier. Confirm chain ID and genesis separately. Changing the everyday key preserves the root address.

**S5. Install an appointment.** The root authorizes a replaceable spending key. An epoch numbers the appointment. The root sequence orders controls independently of the ordinary account sequence.

1. Authenticate the outer asset transaction under the current signing root with context `postfiat-l1-v2/tx/v1`. Require the current epoch and the next root sequence. An absent authority starts at zero. An existing authority with no explicit root sequence uses its epoch. The executor rejects a root epoch or sequence mismatch as `bad_key_epoch`.
2. Use `AppointEverydayKey` only at epoch zero and `ReplaceEverydayKey` thereafter. Omit the optional `everyday_scheme` for ML-DSA-87. An explicit ML-DSA-87 string in this particular field is invalid. The only accepted explicit value is the built SHAKE successor. First appointments and replacements both require an eligible scheme at execution height (§5). Only the first may supply an initial spending limit.
3. Decode standard Base64. An ML-DSA-87 appointment uses 3,456 key characters and 6,172 consent characters. Validate key encoding. Reject an everyday key equal to the address key or the signing root recorded for the resulting epoch. Reject a fingerprint already in the appointment index. Fingerprint reuse yields `everyday_key_in_use`, including reuse by the same account.
4. Verify the new key's consent under `postfiat.account.appointment.consent.v1`. Its message is `serde_json::to_vec` of the ordered tuple `[chain_id, genesis_hash, protocol_version, account, current_epoch, resolved_algorithm_id, everyday_public_key_base64]`. Consent binds the proposed key and account. The outer root authorization also covers the limit. Invalid consent at this check yields `invalid_appointment_consent`.
5. Advance the epoch by checked addition or reject `epoch_overflow`. Close the old history interval at height h, open the new one at h, index the new fingerprint and store the new key and scheme. History intervals include the start and exclude the superseding height. The executor records the accepted root sequence separately when it differs from the new epoch.

### Rotate a signing root

The address-forming public key remains in the asset envelope for account and
intent derivation. `RootAuthority::active_root` selects the signing key from
the current epoch, defaulting to the address key. This distinction preserves
historical addresses and allows proactive rotation (Appendix [2–5]).

1. At a positive epoch prepare a `ReplaceEverydayKey` with fresh everyday
   consent. The incoming offline device calls `RootBackup::accept_rotation`
   with the original and current public keys. It creates a profile-2 backup
   and adds `rotation = {next_root_hex, acceptance_base64}`.
2. The incoming SHA2-256s root signs the compact Serde tuple
   `[consent_bytes, current_root_hex, next_root_hex]` under
   `postfiat.account.root.rotation.v1`. The first element is a byte array
   binding chain, genesis, protocol, account, epoch and next everyday key.
   The current root signs the complete control, including that proof.
   Charge one extra root verification. In `apply_control`, rotation on a
   first appointment, noncanonical next-key hex, reuse of the address or a
   recorded signing root, and invalid acceptance return `invalid_root_rotation`.
3. After both signatures and everyday consent verify, close the preceding
   epoch and commit the new root with the new appointment. Subsequent edits
   inherit it. A replay fails the sequence or epoch check. The old private
   key cannot authorize a fresh control. Keep the incoming backup offline
   and confirm the finalized epoch before use.

See `crates/execution/src/root_accounts.rs`, `crates/node/src/state_commitment.rs`
and `wc1_root_rollover_revokes_old_signer_and_onboards_after_retirement` in
`crates/rpc_sdk/tests/root_accounts.rs`. Coordinate this consensus rule across
validators before use. No historical epoch field is emitted for an unrotated root.

## 4. What an everyday transfer signs

**S6. Construct M.** For an ordinary transparent transfer without an Orchard deposit binding, start with `postfiat.transfer.v1` and LF. Append each field below as `name=value` followed by LF, including the last. Use decimal integers, the canonical addresses and the actual genesis digest text.

```text
chain_id, genesis_hash, protocol_version, address_namespace, transaction_kind,
signature_algorithm_id, from, to, amount, fee, sequence
```

The namespace is `postfiat.address.v1` even for root-derived accounts. The kind is `transparent_transfer`. The outer `algorithm_id` must equal the signed `signature_algorithm_id`. Carry the raw key and signature as lowercase `public_key_hex` and `signature_hex`. Legacy signing uses the transaction context in S5 and no everyday intent.

For a root account resolve the supplied everyday intent, defaulting to SHA3-384 and epoch 1. It must match genesis and the current nonzero epoch. Define

```text
I = "postfiat.everyday.intent.v2" || 00 || hash_tag || BE64(epoch)
hash_tag = 00 for SHA3-384, 01 for SHA-384
context = "postfiat.account.everyday.v1/" || BE64(epoch)
```

Append I to the field lines only for a nondefault intent. Sign M directly under the 37-byte context. A lane using `everyday_lane_context` appends its own domain bytes to this context. An ordered transfer adds nothing.

**S7. Identify the transaction.** For the root-profile everyday transfer, form `B = I || algorithm_id || 00 || M` even when M omits the default suffix. The ID is `hex(C(09 || "postfiat.tx-intent.v2" || BE32(len(B)) || B))` with one leading byte 0x09. Two fresh signatures on the same intent give the same ID. The legacy fallback in `transfer_tx_id` instead appends the algorithm, public key and signature lines to M before domain hashing. Never use the ID in place of M for signing.

### Reproducible encoding vector

This synthetic vector tests serialization only. The all-zero genesis digest is a placeholder. Run with Python 3 from any directory.

```python
from hashlib import sha3_384

root = bytes(range(64))
sender = "pf" + sha3_384(
    b"postfiat.address.v2\0SLH-DSA-SHA2-256s\0" + root
).hexdigest()[:64]
assert sender == "pff54f911e2b54a71d9b15dfb45d82bedebad415dc727c3a9905c7bb36982e75d8"
epoch = (2).to_bytes(8, "big")
intent = b"postfiat.everyday.intent.v2\0\0" + epoch
message = (
    "postfiat.transfer.v1\nchain_id=sample\ngenesis_hash=" + "00"*48 +
    "\nprotocol_version=1\naddress_namespace=postfiat.address.v1\n"
    "transaction_kind=transparent_transfer\nsignature_algorithm_id=ML-DSA-87\n"
    "from=" + sender + "\nto=pf" + "11"*32 + "\namount=25\nfee=400\nsequence=9\n"
).encode() + intent
body = intent + b"ML-DSA-87\0" + message
assert (len(message), len(body)) == (483, 530)
txid = sha3_384(b"\x09postfiat.tx-intent.v2" +
                len(body).to_bytes(4, "big") + body).hexdigest()
assert txid == ("f7e3e38c871419c229420f6c66c78c73a700ac6a4e38bab9"
                "1b5dc4ef5054795f6a1713a4d0a9b0c91d05dbc4c214fcfd")
```

## 5. Which signatures count at height h

**S8. Apply the effective schedule.** For a root ledger with the everyday key index, let H be the earlier of the configured ML-DSA-87 everyday and FastPay retirement heights, using the sole value if only one exists. Let A be the effective height of a matching SHAKE-256s successor schedule. Evaluate both at execution height h.

| State at h | Eligible for first appointment or replacement | Existing ML-DSA-87 appointment |
| --- | --- | --- |
| H absent or h < H, even if A has passed | ML-DSA-87 | Can still authorize an ordinary transfer |
| h ≥ H and (A absent or h < A) | None | Retired |
| Both heights reached | SHAKE-256s, with build support | Retired. Installing a successor restores everyday authority under the new key. |

The earliest possible successor appointment is `max(H, A)` when both exist. For A = 90 and H = 100, SHAKE fails at 99. At 100 an epoch-zero account can appoint it directly and an existing account must replace its key. No account switches automatically. Even A = H leaves a spending interruption until the new appointment executes. Root rotation also needs a valid replacement, so it cannot bypass a gap. This is the migration limit relevant to the [Ethereum roadmap](https://pq.ethereum.org/). Proactive root rollover changes custody within a suite. It creates no period of dual everyday eligibility.

An account enters **recovery** at retirement if it lacks a currently eligible successor appointment. It leaves recovery once that appointment is effective. This changes the witnesses for a root payment. It never restores spending power to the retired key.

| Operation | Required witnesses after envelope and sequence checks |
| --- | --- |
| Ordinary root-profile transfer | Current eligible everyday key only. Verify matching epoch, scheme and key. An intent mismatch yields `sender_mismatch`, inactive suite `everyday_scheme_retired`, invalid signature `bad_signature`. |
| `RootPayment` while `requires_account_recovery` is false | Outer root signature plus a valid approval from the appointed key at the matching epoch |
| `RootPayment` during recovery | Outer root signature and **no** everyday approval. |

A missing approval in normal mode or an extra one in recovery yields `bad_payment_mode`. The approval context is `postfiat.account.payment.approval.v1`. Serialize `[chain, genesis_hash, version, "root_native_payment", 2, account, epoch, sequence, fee, recipient, amount]` as compact Serde JSON. Append the serialized memo list only when nonempty. Changing the fee invalidates the approval.

**Worked rotation.** Suppose H = 100 and the successor activates at 103. At 99 the appointed ML-DSA-87 key at epoch 2 can authorize sequence 9 when the ordinary sequence is 8 and all payment checks pass. Repeating it after success fails `bad_sequence`. At 100 an otherwise current ML-DSA-87 transfer fails even with a fresh signature. At 103 the root can replace the key. If the current root sequence is 5 the replacement supplies epoch 2 and root sequence 6. Success sets epoch 3 and root sequence 6. The ordinary sequence remains 9. The old intent now fails `sender_mismatch`. Root payments again require approval, this time from the successor.

**Executable cases.** The SDK rollover test cited in §3 rejects a malformed countersignature, accepts rotation at height 2, rejects replay and the displaced signer, then accepts the new signer at height 3. On a separate fresh account with H = 4 and A = 5, the same first appointment fails at 4 and succeeds at 5. This test covers delayed onboarding. The A < H example above follows from `LedgerState::allows_appointment`.

**S9. Meter gross native debits.** For width W, the spending window is `floor((h − 1) / W)`. Carry prior usage in the same window, otherwise start at zero. Reject backward windows, zero height or zero width. Checked addition rejects overflow. For a nonzero debit reject usage above the limit. At W = 10, a limit of 100 and 70 used, an amount of 25 plus fee 5 reaches the limit at height 10. Fee 6 exceeds it. Height 11 starts a new window. This is a meter example, independent of minimum fees. If the committed receipt starts with `tec_`, the fee-claim path can burn the fee and consume the sequence even though the recipient received nothing. Read the sender state again before signing a retry.

## 6. Validator registration and bandwidth

**S10. Bind each role.** First compare the roster length to the genesis validator count and the cap effective at block 1. The profile requires replicated state v2 at height 0 and consensus v2 and compact votes from height 1.

The **descriptor digest** commits all registrants to the same starting configuration. `ValidatorGenesis::descriptor_digest` hashes the domain `postfiat.validator.genesis.v2`, the length-prefixed genesis JSON with the validator profile removed, a 32-byte nonce, governance threshold and roster, and the validator roster digest. Removing the profile avoids including the signatures being generated.

For each proof, use context `postfiat-l1-v2/registry-control/v2`. Define `L(x) = BE32(len(x)) || x` over bytes. With all three keys present the registration message has the following layout. Bare two-digit values denote single hex bytes.

```text
member  = L(validator_id) || 01 || 02 || L(vote_key)
          || 00 || 03 || L(emergency_key) || 03 || L(link_key)
message = 00 || L(chain_id) || descriptor_digest[48] || member || slot
```

| Slot | Key | Verification rule |
| --- | --- | --- |
| 0 | Vote | ML-DSA-87 signature for this member |
| 2 | Emergency | SLH-DSA-SHA2-256s signature under the emergency key |
| 3 | Link | SLH-DSA-SHA2-256s signature under the link key |

`registration_message` accepts precisely these slots. Slot 1 has no assigned proof in this format. Moving an emergency proof to the link slot changes both the key selection and signed message. Reject noncanonical proof hex and any proof with a length other than twice the signature byte count.

A registration proves possession for that descriptor. Verify votes against the committee at the vote height. A transport hello uses its own verifier, with link authentication in v1 and vote-key authentication in v2. Neither handshake counts as a vote.

**S11. Budget the actual wire.** A transfer carrying an ML-DSA-87 public key and signature spends 7,219 raw bytes or 14,438 hex characters before field names. The SHAKE successor uses 64 + 29,792 = 29,856 raw bytes or 59,712 hex characters, an increase of 45,274 characters per transfer. Budget for the signed envelope as well as these two fields. Compact vote sets replace keys with committee positions. V2 uses a 55-byte header and per vote a two-byte position, one-byte scheme tag, two-byte length and signature. Seventeen ML-DSA-87 votes occupy `55 + 17 × (5 + 4,627) = 78,799` bytes before outer framing. Verification still scales with signer count.

### Security limits

The provider reports category 3 for ML-DSA-65 and 5 for the other suites. Which commitment an attacker must break depends on the operation.

| Object | Bits retained | Generic classical work to find any colliding pair |
| --- | ---: | ---: |
| Legacy address body | 160 | About 2^80 |
| Root address body | 256 | About 2^128 |
| Descriptor digest | 384 | About 2^192 |

These birthday estimates concern freely chosen pairs. Taking over an existing address would require matching a fixed target and satisfying any stored key checks. A signature over a descriptor cannot distinguish two inputs with the same digest. Single-key test vectors give no security reduction for adaptive compromise across many accounts.

For a lost everyday key, use the current signing root to install a fresh appointment. Rotation requires custody of that signing root. Loss of its secret before rotation remains unrecoverable through this procedure.

## 7. Rule → code → test

Paths start at `crates/`. Run the provider vectors with `cargo test --release -p postfiat-crypto-provider --features new-devnet-accounts signature::tests`.

| Rules | Implementation | Focused check |
| --- | --- | --- |
| S1–S3 | `crypto_provider/src/signature.rs` · `AllowedSchemes`, `verify`, `sign_inner` | `crypto_provider/src/signature/tests.rs` · `wrong_length_keys_and_signatures_refused_without_panicking`, `acvp_external_pure_sigver_and_siggen_known_answer_vectors`, `slh_hedged_signatures_bind_message_context_and_scheme` |
| S4 | `crypto_provider/src/address.rs` · `parse_address` and `types/src/root_accounts/address.rs` · `RootAddress::derive` | Same files · `published_vectors_match_the_implementation`, `account_intents_bind_the_network_hash_and_object_domain` |
| S5 | `execution/src/root_accounts.rs` · `apply_control` and `types/src/transactions_mempool_receipts.rs` · `EverydayKeyAppointment::verify_consent` | `execution/src/account_profile_tests.rs` · `appointment_requires_a_previously_unappointed_key` checks reuse and unchanged state |
| S6–S7 | `types/src/transactions_mempool_receipts.rs` · `UnsignedTransfer::signing_bytes` and `execution/src/tx_hashing.rs` · `transfer_tx_id` | §4 vector covers nondefault intent. `execution/src/rejected_fee_claim_execution_tests.rs` · `legacy_payment_scheme_errors_preserve_receipt_text_and_ledger` covers legacy rejection |
| S8–S9 | `types/src/market_nav_asset_types.rs` · `allows_appointment`, `requires_account_recovery`, `execution/src/entrypoints.rs` · `verify_account_signature` and `execution/src/root_accounts.rs` · `verify_payment_mode` | `types/src/root_accounts.rs` · `gross_native_budget_spans_edits_and_resets_at_the_first_block_of_a_window` and `execution/src/rejected_fee_claim_execution_tests.rs` · `native_guard_bounds_amount_and_fee_for_both_payment_carriers`. The H = 100 example is derived. The SDK test in §3 exercises H = 4. |
| S10 | `types/src/validator_profile.rs` · `registration_message`, `check_proofs` | `types/src/validator_profile/tests.rs` · `registrations_rotation_and_retirement_follow_effective_heights` constructs all three proofs. The fixture omits the independent account governance roster required by `Genesis::validate`, which it unwraps before the rotation assertions. Do not rely on those assertions as passing evidence. |
| S11 | `types/src/compact_vote.rs` · `compact_vote_set_v2_len` | Same file · `preallocation_and_slot_checks`, `codec_size_delta` |

Read the appendix by design question. References 1–2 concern the provider interfaces, 3–5 concern migration and custody, and 6 concerns signature size. The last link leads to the Falcon specification. Its catalog title also mentions Algorand, for which this document makes no implementation claim.

## Appendix: Academic Literature & Standards

1. [FIPS 204: Module-Lattice-Based Digital Signature Standard (ML-DSA)](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.204.pdf) — National Institute of Standards and Technology (NIST) (2024).
2. [FIPS 205: Stateless Hash-Based Digital Signature Standard (SLH-DSA)](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.205.pdf) — National Institute of Standards and Technology (NIST) (2024).
3. [Ethereum Foundation Post-Quantum Roadmap](https://pq.ethereum.org/) — Ethereum Foundation Post-Quantum Research (2025).
4. [Post-Quantum Readiness in EdDSA Chains](https://eprint.iacr.org/2025/1368) — Foteini Baldimtsi, Konstantinos Chalkias, Arnab Roy, Mahdi Sedaghat (2025).
5. [Bitcoin BIP-360: Pay-to-Merkle-Root (P2MR) Quantum-Resistant Outputs](https://github.com/bitcoin/bips/blob/master/bip-0360.mediawiki) — Hunter Beast, Ethan Heilman, Isabel Foxen Duke (2025).
6. [Algorand Post-Quantum State Proofs & Falcon Lattice Signatures](https://falcon-sign.info/falcon.pdf) — Pierre-Alain Fouque, Jeffrey Hoffstein, Paul Kirchner, Vadim Lyubashevsky, Thomas Pornin, Thomas Prest et al. (2020).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. ML-DSA binds a message and context under an explicit parameter set. | The provider checks context length, key length, signature length and scheme. | `crates/crypto_provider/src/signature.rs` · `verify`, `check_context`, `sign_with_seed` | Vector agreement leaves entropy, key import policy and per-caller hedging open. |
| 2. SLH-DSA separates parameter sets and authenticates the supplied message. | The SHA2 root and optional SHAKE successor have distinct scheme tags. | `crates/types/src/root_accounts.rs` · `ROOT`, `SUCCESSOR` and `crates/crypto_provider/src/signature.rs` · `is_built` | No evidence that an HSM supports these seed interfaces or every full message. |
| 3. Migration needs a plan for exposed accounts, consensus and proof systems. | Appointment epochs and validator registrations change authorities separately. | `crates/execution/src/root_accounts.rs` · `apply_control` and `crates/types/src/validator_profile.rs` · `check_proofs` | The roadmap is comparative. It supplies no Orchard sunset or aggregate verifier here. |
| 4. Previously exposed elliptic-curve keys complicate migration. | A root controls new appointments. AssetOrchard still checks spend authorizations. | `crates/privacy_orchard/src/asset_orchard.rs` · `verify_spend_authorizations` | Account rotation cannot change historical disclosure or prove a safe migration of existing notes. |
| 5. Separate address commitment and spending policy. | The original key forms the address. Epoch state selects the signing root. | `RootAuthority::active_root` · `RootBackup::accept_rotation` | Proactive rotation requires both devices. |
| 6. Compact lattice signatures reduce individual witness size. | Compact sets omit repeated public keys and retain one signature per signer. | `crates/types/src/compact_vote.rs` · `compact_vote_set_len`, `codec_size_delta` | The linked specification describes Falcon. It does not establish Algorand state-proof semantics or any Falcon implementation here. |
