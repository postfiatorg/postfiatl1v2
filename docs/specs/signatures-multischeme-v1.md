# Signature suites and signing authority

At `db159c4e1`, the signature provider answers whether a particular key
verified particular bytes. Account state, committee membership and the
effective height decide whether that key could authorize the operation.
A successful provider test answers only the first question.

## Select a suite

`crates/crypto_provider/src/signature.rs` defines `SignatureScheme`,
`is_built`, `public_key_len`, `signature_len` and `MAX_SIGNATURE_CONTEXT_BYTES`
(255). These are raw lengths before encoding. `verify` checks lengths and
context and dispatches by scheme. `AllowedSchemes::parse` adds the selected
allowlist. The default list permits ML-DSA-65.

| Algorithm | Public key | Signature | Availability and use |
| --- | ---: | ---: | --- |
| ML-DSA-65 | 1,952 | 3,309 | Built, legacy default |
| ML-DSA-87 | 2,592 | 4,627 | Built, root profile everyday key and active validator suite |
| SLH-DSA-SHA2-256s | 64 | 29,792 | `slh-sha2`, root authority and emergency validator suite |
| SLH-DSA-SHAKE-256s | 64 | 29,792 | `experimental-slh`, candidate everyday successor |

Check `scheme_metadata_matches_standards_and_cnsa_policy`,
`allowed_schemes_default_is_ml_dsa_65_only_and_refuses_others`,
`wrong_length_keys_and_signatures_refused_without_panicking` and
`cross_scheme_confusion_refused_both_ways` in
`crates/crypto_provider/src/signature/tests.rs`. Equal lengths cannot
distinguish the two SLH variants. Enabling a feature alone grants no authority.

## Identify the signer

1. **Address.** Legacy `parse_address` in `crates/crypto_provider/src/address.rs`
   handles the 40-hex-digit body. For the root profile,
   `crates/types/src/root_accounts/address.rs` · `RootAddress::derive` hashes
   the v2 domain, root algorithm and 64-byte public key with the selected
   `ChainHash`, truncating to 32 bytes. Canonical text is `pf` plus 64 lowercase
   hex digits. `checksummed` is a display transformation. It cannot establish
   the destination chain. `account_intents_bind_the_network_hash_and_object_domain`
   checks intent separation.
2. **Appointment.** In `crates/types/src/root_accounts.rs`, `ROOT`,
   `EVERYDAY` and `SUCCESSOR` assign the roles above. In
   `crates/execution/src/root_accounts.rs`, `apply_control` checks the root
   algorithm, current epoch and appointment policy. The first appointment
   selects ML-DSA-87. The next epoch uses checked addition. Validation of
   the proposed key's encoding does not prove possession of its private key.
3. **Daily spending.** `everyday_context` appends the big-endian epoch to
   the account context. `everyday_lane_context` extends it with the lane domain.
   `after_debit` accounts for gross spending across a fixed window. See
   `gross_native_budget_spans_edits_and_resets_at_the_first_block_of_a_window`
   and `crates/execution/src/rejected_fee_claim_execution_tests.rs` ·
   `native_guard_bounds_amount_and_fee_for_both_payment_carriers`.
4. **Root payment.** After outer root authentication, `verify_payment_mode`
   in `crates/execution/src/root_accounts.rs` requires the appointed key's
   approval and matching epoch before retirement. It accepts no everyday
   approval in the retired branch. The approval preimage includes chain,
   genesis, protocol, sequence and fee. This is a conditional payment rule,
   not a general two-signature security proof.
5. **Validator.** `crates/types/src/validator_profile.rs` defines `ACTIVE`,
   `EMERGENCY`, `LINK_ENVELOPE_CONTEXT` and `REGISTRATION_CONTEXT`.
   `registration_message` and `check_proofs` bind registration to its
   descriptor. See `crates/types/src/validator_profile/tests.rs` ·
   `registrations_rotation_and_retirement_follow_effective_heights`.
   `crates/node/src/transport_session.rs` · `Version::verify` authenticates
   a session handshake separately from a consensus vote.

## What signing and verification tests establish

`sign` and `sign_with_seed` in `crates/crypto_provider/src/signature.rs`
expose different randomness interfaces. For ML-DSA the latter supplies
32 bytes of signing randomness. The all-zero input selects deterministic
signing. This input is distinct from a key-generation seed or an expanded
secret key. `ml_dsa_65_sign_inner` and `ml_dsa_87_sign_inner` decode the
private key and use a zeroizing temporary. This says nothing about every
caller-owned copy, hardware entropy, fault detection or key destruction.

The provider tests include `acvp_external_pure_sigver_and_siggen_known_answer_vectors`,
`slh_pure_verification_matches_all_nist_external_256s_cases` and
`slh_hedged_signatures_bind_message_context_and_scheme`. These check specific
vectors and contexts. They do not certify a cryptographic module, a hardware
signer, uniform hedging at every call site or an operational signing lifetime.

A 48-byte chain digest, a truncated address and a signature have different
security properties. A category assigned to an algorithm cannot be assigned
to the whole system without a composition argument. Public-key repetition
also costs bytes. A single raw ML-DSA-87 key plus signature needs 7,219 bytes.
`crates/types/src/compact_vote.rs` · `CompactVoteSet::from_signatures` uses
committee positions for votes. It still carries the individual signatures.

**SPEC ONLY / NOT YET IMPLEMENTED** — replacing an address root in place
through a Merkle script tree, threshold root custody as an account rule,
Falcon certificates, and automatic migration of classical Orchard notes.
An everyday key change leaves the root commitment and historical exposures
intact. No dual-mode reduction or adaptive multi-user bound is asserted.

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
| 5. A Merkle commitment can avoid a permanently exposed key path and defer disclosure of spend conditions. | The address commits to one root algorithm and public key. | `crates/types/src/root_accounts/address.rs` · `RootAddress::derive` | No spend tree, hidden alternate branches or in-place root agility. A display checksum carries no network authority. |
| 6. Compact lattice signatures reduce individual witness size. | Compact sets omit repeated public keys and retain one signature per signer. | `crates/types/src/compact_vote.rs` · `compact_vote_set_len`, `codec_size_delta` | The linked specification describes Falcon. It does not establish Algorand state-proof semantics or any Falcon implementation here. |
