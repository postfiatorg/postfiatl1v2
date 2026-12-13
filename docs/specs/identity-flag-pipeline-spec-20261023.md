# Identity eligibility and shadow review

## 1. Normative identity contract

**Only a successful registry check establishes eligibility in this contract.** The
[Rust implementation](../../crates/consensus_cobalt/src/identity.rs) is a
deterministic state machine for a trusted Post Fiat ledger snapshot. It runs
locally. Live consensus admission, ledger persistence and token transfer hooks
are outside this implementation. The [shadow replay](../../benchmarks/ai-governance/identity-flag-20261023/README.md)
has no authority over any registry, score, threshold or seat.

### 1.1. The `did:postfiat` method [1]

The registry for a network MUST process authenticated operations in finalized
ledger order. A verifier MUST obtain the DID state, policy, status and Unix
seconds from the same trusted snapshot. Never accept snapshot time or registry
state from the presenter. Reconstruct historical state by replaying finalized
operations through the target block. Check current grants against current state.

A DID is `did:postfiat:<network>:<digest>`. Network names and tokens match
`[a-z0-9-]{1,64}`. The digest is lowercase hex SHA3-384 over
`postfiat/identity/genesis/v1`, a zero byte and the compact JSON of the genesis
`Keys`. The fields in order are `authentication`, `assertionMethod` and
`capabilityInvocation`, each a byte array for a distinct ML-DSA-65 public key.
There are no implicit aliases across networks or domains.

| Operation | Required behavior in [did.rs](../../crates/consensus_cobalt/src/identity/did.rs) |
| --- | --- |
| Create | `DidChange` with previous version 0, matching genesis digest, all three keys and a genesis capability signature creates version 1. Reject any existing ID, including tombstones. |
| Resolve | Return the self-controlled DID document as DID JSON with three versioned method IDs `<did>#<relationship>-<version>`. Each relationship references its own key. `publicKeyMultibase` uses lowercase base16 with prefix `f`. Return `created`, `updated`, decimal `versionId` and `deactivated` metadata. |
| Update | Require the exact current version and current capability signature over the replacement set, DID, timestamp and prior version. Increment the version. Superseded method references immediately lose authority. |
| Deactivate | Authorize an update with null keys. Keep an irreversible tombstone. Never accept a later update or recreation. |

`updated` MUST match ledger time and cannot move backwards. Resolution failures
return a null document and `invalidDid` or `notFound`. Tombstones return
`deactivated: true`. No recovery key or off-ledger reset exists. Protect the
capability key separately and rotate before losing control.

### 1.2. Credential and presentation profile [2]

[credential.rs](../../crates/consensus_cobalt/src/identity/credential.rs)
defines a closed VC v2.0 JSON profile. Parse untrusted input using
`Credential::from_json` or `Presentation::from_json`. Both objects require the single
`@context` entry `https://www.w3.org/ns/credentials/v2`. Reject missing,
duplicate or unknown fields. Do not fetch remote contexts, keys or status on
behalf of a presenter.

* A VC has `id` equal to `<issuer>#vc-<token>`, `type` equal to
  `["VerifiableCredential","urn:postfiat:claim:<topic>"]`, an active issuer
  DID distinct from the holder, and `credentialSubject.id` equal to the
  registered holder. Each topic represents a positive assertion. Require
  `validFrom <= ledger time < validUntil`. Use real UTC calendar dates in
  `YYYY-MM-DDTHH:MM:SSZ` form throughout. The issuer MUST sign with the current
  `assertionMethod`.
* `credentialStatus` MUST be a `BitstringStatusListEntry` for `revocation`.
  The `statusListCredential` is `<issuer>/revocations`. The entry ID appends
  `#<index>` to that URL. The index is a canonical unsigned decimal string.
  Read the signed registry snapshot locally. Its 16,384 bytes follow
  [W3C bit ordering](https://www.w3.org/TR/vc-bitstring-status-list/#bitstring-encoding)
  with index zero at the most significant bit of byte zero. A set bit,
  out-of-range index, absent, expired or superseded list denies the claim.
  This profile uses a native signed registry update for the bitstring.
* A VP has `id` equal to `<holder>#vp-<token>`, `type` equal to
  `["VerifiablePresentation"]`, an active `holder` DID and a
  `verifiableCredential` array. Sign the entire VP, including the secured VCs,
  with the holder's current `authentication` key. The proof domain is the
  registry owner's DID. The verifier MUST supply a fresh 32-byte nonce bound
  to the action and account. `Presentation::challenge` hashes the compact
  JSON pair `[account,nonceBytes]` with the genesis hash construction using
  domain `postfiat/identity/challenge/v1`. The caller MUST expire and consume
  the nonce atomically with the action. The read-only check is repeatable.

**Signing format.** Use the native ML-DSA-65 context API and UTF-8 compact
JSON in the exact Rust struct declaration order, with no trailing newline.
The public `signing_bytes()` methods define the bytes. VC and VP proofs use
type `urn:postfiat:ml-dsa-65-proof:v1`, exact `verificationMethod` and
`proofPurpose`, and lowercase hex `proofValue`. Empty only the outer
`proofValue` for signing. DID and registry changes use detached signatures.
The contexts are `postfiat/identity/did/v1`, `postfiat/identity/registry/v1`,
`postfiat/identity/credential/v1` and `postfiat/identity/presentation/v1`,
respectively for DID, registry, VC and VP. This is a Post Fiat proof format.
Generic Data Integrity verification and selective disclosure are outside it.

### 1.3. Eligibility [3]

[registry.rs](../../crates/consensus_cobalt/src/identity/registry.rs) separates
three responsibilities. The **Identity Registry** binds an account or
validator ID to an active DID. The **Trusted Issuers Registry** authorizes
each issuer for specific topics. The **Claim Topics Registry** specifies the
nonempty set required by the policy. The registry owner is fixed at genesis and must remain active.

The owner's current capability key MUST authorize each bind, replacement,
removal, trust change and topic change. Only a trusted issuer's current
capability key can publish its own expiring list. A new list MUST preserve
every revocation. All changes bind the owner, current method ID and next
registry sequence, starting at 1. Reject a failed write without consuming
the sequence. After key rotation require new proofs and, for an issuer, a
new list signed under the current version.

`IdentityRegistry::is_verified` returns `Ok(())` only for a registered account
with a valid VP and exactly one verified credential per required topic.
Reject duplicate IDs, duplicate topics, extra claims, empty policy and
all verification errors. Recheck every action, including incumbents.
A missing list can be retried after publication but cannot grant access.
Asset policy, including any freeze or transfer limits, remains a separate
check. No flag, domain boolean or model output is a registry argument.

**Security and privacy.** Signed versions and sequences constrain replay and
substitution. Require authenticated finality to prevent rollback or omission.
Bound input sizes and rate-limit verification at the transport boundary.
Keep personal information and presentations off ledger. Exchange them over
authenticated private channels. Public identifiers and stable status indices
can correlate activity. Fetch whole status snapshots independently of
verification. The verifier authenticates issuer statements. The relying party
remains responsible for the issuer's assurance level and the underlying facts.

## 2. Check whether the round can tell you anything

**R1. Count coverage before counting flags.** A round freezes the list of candidates, identified by `validator_id`, and their domain-verification status. A packet is a Markdown file that the evidence team builds for one candidate from public sources. Missing packets count as gaps in the review.

Reproduce this table from `fixtures/round_28_candidates.json` in the package. Group candidates by whether they have a `packet_path` and by `domain_verified`.

| Domain verified | Packet present | Packet absent | Total |
| --- | ---: | ---: | ---: |
| Yes | 20 | 29 | 49 |
| No | 0 | 12 | 12 |
| Total | 20 | 41 | 61 |

Coverage is 20/61 (32.8%). All 12 candidates without verified domains lack packets. Repeating inference cannot fill those gaps.

## 3. Read a candidate row

**R2. Separate three fields in `flags.json`.**

| Field | Question | Values |
| --- | --- | --- |
| `admissibility` | Can the replay supply an answer? | `admissible` or one of seven failure classes in §5 |
| `model_classification` | Does the model find the identity unsupported or the institution and domain contradictory? | `flag` or `clear` for an admissible answer, otherwise JSON null |
| `identity_flag` | What can the shadow review conclude? | `flag`, `clear` or `unverified_pending` |

A null model answer is different from a model answer of `clear`. Retain the failure class so a reviewer can tell them apart.

## 4. Compute the flag

**R3. Preserve adverse findings.** The `interim_domain_only` rule accepts only literal true for the domain check. The replay passes an empty history. Neither domain evidence nor a clear model answer grants registry eligibility.

| Admissible answer | Domain verified | Published result |
| --- | --- | --- |
| `flag` | Either | `flag`, including institution/domain contradictions |
| `clear` | Yes | `clear` |
| `clear` | No or missing | `unverified_pending` |
| None | Either | `unverified_pending` |

The historical September run asked about institutional recognition. Treating a zero score as a flag would have selected 33 candidates, including 23 whose packets described their identities as established or likely. The current prompt asks about evidence instead. These older results cannot estimate its accuracy.

## 5. Decide whether a model answer is admissible

**R4. Check the four files.** Each owner runs the same requests twice. The CLI checks that each host record names the supplied owner, uses run indices 1 and 2 without repeats and names one provider host ID per owner. The IDs must differ between owners. A host-record problem discards the runs. The comparator requires exactly four runs split two each across two owner labels. Otherwise the round is an `outage` and no candidate can be flagged. The comparator enforces the same host checks for library callers.

**R5. Compare each slot.** A slot is a numbered position in a batch of 32 requests. Each file must contain exactly one result per slot. Duplicate results are invalid. It records the first missing result or stale request hash it observes. Outage takes precedence. For a complete slot with matching requests, it compares the pair of raw response content and finish reason across the four runs, then validates the common response.

| Observation | Class | Effect |
| --- | --- | --- |
| A slot is absent in one file | `missing` | No answer for this slot |
| One request digest differs from the expected one | `stale` | No answer for this slot |
| One answer adds a space, or one finish reason changes | `divergent` | No answer for this slot. Set `replay_unreliable`. |
| All four agree but finish with anything except `stop` | `truncated` | No answer even with identical content hashes |
| The common response has the wrong validator ID or packet hash | `wrong_echo` | The answer cannot be attributed to this request. |
| Malformed JSON, unexpected fields, invalid classification or invalid citations or reasons | `invalid` | Discard the answer. |

A scoring answer has exactly five fields. It echoes `validator_id` and `packet_sha256`, gives a `classification` of `clear` or `flag`, and supplies two sorted lists without duplicates. The first, `cited_fields`, must name at least one of the ten packet sections in `response_schema_v1.json`. The second, `reason_codes`, must be empty for clear and nonempty for flag. The only codes are `identity_not_established` and `institution_domain_contradiction`.

**R6. Account for padding.** Extra requests fill the final batch so each run uses the same schedule. The only valid padding content is exactly `{"pad":true}`. Any inadmissible pad voids otherwise admissible candidates in its batch. The first bad pad in slot order supplies their class and `voided_by_padding_slot`. Existing failures keep their own class.

With 55 packets, slots 0–31 fill batch 0. Slots 32–54 and nine pads fill batch 1. Change one run's slot 55 to `{"pad":false}`. The 23 otherwise valid candidates in batch 1 become divergent and `unverified_pending`. Batch 0 stays unchanged. Make that edit in all four runs instead and the pad is invalid. The same 23 candidates lose their classifications, but that edit alone leaves `replay_unreliable` false. This field reports divergence, so it cannot serve as a general health check.

## 6. Rebuild the requests and verify the inputs

**R7. Check the expected hashes.** A pin is a digest recorded in advance. A newly supplied digest cannot authenticate the publisher of the data that accompanies it. Compare the round's independently retained manifest section with `manifest_section()`. A mismatch or changed deterministic file makes every candidate stale.

The execution profile fixes `Qwen/Qwen3.8-27B-FP8` revision `017b9c7af6b5689d5dd426a76e0bc077eb5ca20a`, the runtime image, deterministic settings, seed 438916795, temperature 0, top-p 1 and thinking disabled. The limit is 2,048 output tokens for scoring and 64 for padding. The host runner checks the prompt, schema and rebuilt request rows. The manifest also pins the host runner and flags schema. Complete runs must echo the profile, prompt, response schema, packet set and request hashes.

| Input | Expected SHA-256 |
| --- | --- |
| `prompt_v1.txt`, exact bytes | `e5a62a6db15443cea8dbb8b1c048309f10d4e7e87c4050b946cfb9941d443f19` |
| Response schema, canonical JSON | `2e383bc3057b1ce7f9a66f351286640470645893c57be8e2a8addc6825b8a609` |
| Execution profile, canonical JSON | `893e74f697dc2d5b48155d7655a8fa2326e7e8305f026743bfcd7b4d9dcab948` |
| v3 sub-scorer | `f71f29ddf00c3825447fc19034340d4ef714b9668345c51e6872586a844c5dc5` |
| Rust entry profile | `86a57c947ed49c4ca178982b7630fe6ed818cb5f390d8b11e9ec89f8e73dee39` |
| Python entry profile | `d7499e793d019a78e5d3743c67d29e3ca235033830ad5fc49eb8f28fa92435bb` |

**R8. Reconstruct the byte sequence.** Canonical JSON here means Python `json.dumps` with sorted keys, ASCII escapes and separators `(",", ":")`, encoded in UTF-8.

1. Sort packets by validator ID. Check SHA-256 over each packet's UTF-8 text. A mismatch raises `ValueError` before comparison. No new report is produced.
2. Hash the concatenated lines `network|validator_id|packet_sha256`, each ending with one LF, for the packet-set digest. Check that the packet set was frozen by the input cutoff. The CLI takes frozen packet digests from the round file. Authenticate this file independently. Library callers can supply a separate `frozen_packet_set`.
3. Hash each canonical request body. After padding, hash the canonical list of all request rows for `requests_sha256`. Round 28 has 20 real slots and 12 pads. Its expected digest is `37f4704665edd8a3180901d5857d8c516ba64bf57326e1576b30776fea91f2d4`. Hashing the indented CLI output file gives different bytes.

## 7. Reconcile the two reports

**R9. Join slots to candidates.** Both reports use canonical JSON followed by one LF and require `"shadow_only": true`.

- `admissibility.json` (`postfiat.identity_flag.admissibility.v1`) lists slots in numeric order, including pads. Inspect request and response digests, status, `outage` and `pins_stale`.
- `flags.json` ([v2 schema](../../benchmarks/ai-governance/identity-flag-20261023/flags_schema_v2.json)) lists candidates by validator ID. A candidate without a slot gets `missing`, even during an outage. A stale manifest overrides all candidate classes. A packet outside a supplied frozen set overrides only its own candidate. Only an admissible candidate retains a model answer, citations and reasons.

Verify that both the eight class counts and the three `counts_by_identity_flag` totals sum to the candidate count, excluding pads. For round 28 with simulated `flag` answers, expect 20 flags, 41 pending and zero clear. With all `clear` answers expect 20 clear and 41 pending. A stale manifest leaves all 61 pending. `evidence_status` describes replay coverage only.

**R10. Keep the result advisory.** Missing or unusable artifacts, legacy binary schemas, mismatched pins, missing or duplicate operators and inconsistent clearance rows resolve to `unverified_pending`. Pending withholds a simulated new seat even with a verified domain. Only clear selects the standard profile. A flag selects the strict profile. Incumbents retain their simulated seats. The replay raises `ShadowOnlyViolation` on binding use.

## 8. Rule → code → test

Reproduce the examples from the repository root. The tests use simulated model replies and require no GPU.

```bash
cargo test -p postfiat-consensus-cobalt --lib identity
cargo test -p postfiat-consensus-cobalt --lib validator_entry_profile
python3 -m pytest -q benchmarks/ai-governance/identity-flag-20261023 python/tests/test_validator_entry_profile.py
python3 benchmarks/ai-governance/identity-flag-20261023/build_fixtures.py --check
```

In the first five rows, paths are relative to `benchmarks/ai-governance/identity-flag-20261023/`. Unqualified functions belong to `identity_flag_pipeline.py` and tests to `test_identity_flag_pipeline.py`.

| Rules | Implementation | Regression case |
| --- | --- | --- |
| R1–R3 | `strict_profile_met`, `build_flags` | `test_adverse_flags_survive_domain_verification`, `test_admissibility_cli_writes_both_artifacts` |
| R4 | `run_file_problems` | `test_run_host.py` · `test_same_provider_host_id_across_owners_is_an_outage` |
| R5–R6 | `compare_runs`, `check_response` | `test_padding_divergence_yields_no_flag_for_its_batch`, `test_wrong_packet_echo_yields_no_flag` |
| R7–R8 | `manifest_section`, `build_requests`, `run_host.py` · `verify_requests` | `test_stale_profile_pin_yields_zero_flags`, `test_builder_emits_identical_request_bytes_on_two_runs` |
| R9–R10 | `artifact_bytes`, `require_shadow`, `binding_flag_input` | `test_flags_artifact_is_canonical_and_sorted`, `test_shadow_only_guard_refuses_every_binding_use` |
| R10 | `python/postfiat_rpc/validator_entry_profile.py` · `resolve_flag_input`, `evaluate` | `python/tests/test_validator_entry_profile.py` · `test_missing_or_invalid_flag_input_is_pending` |
| R3 | `crates/consensus_cobalt/src/validator_entry_profile.rs` · `identity_flag`, `meets_strict_profile` | Sibling `validator_entry_profile_tests.rs` · `validator_entry_profile_reproduces_every_shared_fixture_byte_for_byte` |

## Appendix A. Decisions of 2026-10-23

The [locked October research specification](../archive/identity-flag-pipeline-20261023.md) records the original proposals. The [execution plan](../plans/active/z2-advisory-flag-execution-plan-20261022.md) records adoption of all ten choices. The three-state rule, retained adverse findings and version 2 entry decisions above supersede the original binary mapping. Weekly runs require a named cost owner. Deleting the model removes its signal for the round. The files stay in the shadow workflow. The research document's proposed promotion conditions grant no current authority.

## Appendix: Academic Literature & Standards

The dates and attributions below identify the catalog entries. The ERC-3643 page also credits Tony Malghem and Luc Falempin and dates creation to 2021.

1. [Decentralized Identifiers (DIDs) v1.0](https://www.w3.org/TR/did-core/) — W3C Decentralized Identifier Working Group (2022).
2. [Verifiable Credentials Data Model v2.0](https://www.w3.org/TR/vc-data-model-2.0/) — W3C Verifiable Credentials Working Group (2025).
3. [ERC-3643: T-REX — Token for Regulated Exchanges](https://eips.ethereum.org/EIPS/eip-3643) — Joachim Lebrun, Kevin Thizy, Adam Boudjemaa (2023).

| Source | Implemented boundary | Remaining integration |
| --- | --- | --- |
| [1] | Versioned DID lifecycle and verification relationships | Finalized ledger storage and recovery policy |
| [2] | Issuer proof, holder proof, time and status validation | External proof-suite interoperability |
| [3] | Account binding, issuer permissions and required topics | Token controls and transaction dispatch |
