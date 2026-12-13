# Identity flags — how to read a shadow round

## 1. Scope, guarantees and limits

**A round can report zero flags even when every model answer says `flag`.** In the round 28 fixture, only 20 of 61 candidates have evidence packets. All 20 have verified domains, which protect them from a flag under the current rule. All 12 candidates without verified domains lack packets. The model cannot flag anyone in that round.

This guide describes the **CODE** at `384b0bf2c`. The [replay package](../../benchmarks/ai-governance/identity-flag-20261023/README.md) evaluates public evidence about validator operators. It produces two reports for review. **Shadow** means the results have no authority to change a score, threshold, validator seat or trusted validator list.

A reviewer can check that four recorded answers agree, that the expected software and inputs match their recorded hashes, and that the rule treats each candidate consistently. This depends on a trusted copy of the round inputs and honest records of who ran the model. Two machines can repeat the same error in a source document.

Binding admission remains **SPEC ONLY**. There is no live credential check or promotion switch in this package. A flag raises a question for review. A clear result establishes neither identity nor eligibility.

## 2. Check whether the round can tell you anything

**R1. Count coverage before counting flags.** A round freezes the list of candidates, identified by `validator_id`, and their domain-verification status. A packet is a Markdown file that the evidence team builds for one candidate from public sources. Missing packets count as gaps in the review.

Reproduce this table from `fixtures/round_28_candidates.json` in the package. Group candidates by whether they have a `packet_path` and by `domain_verified`.

| Domain verified | Packet present | Packet absent | Total |
| --- | ---: | ---: | ---: |
| Yes | 20 | 29 | 49 |
| No | 0 | 12 | 12 |
| Total | 20 | 41 | 61 |

Coverage is 20/61 (32.8%). The more useful denominator is the 12 candidates who could be flagged if their evidence supported it. Coverage for that group is **0/12**. Repeating inference on the existing packets cannot improve that figure. The review needs evidence for the missing candidates before it can measure the usefulness of this rule.

## 3. Read a candidate row

**R2. Separate three fields in `flags.json`.**

| Field | Question | Values |
| --- | --- | --- |
| `admissibility` | Can the replay supply an answer? | `admissible` or one of seven failure classes in §5 |
| `model_classification` | Does the model find the identity unsupported or the institution and domain contradictory? | `flag` or `clear` for an admissible answer, otherwise JSON null |
| `identity_flag` | Does the answer warrant review under the current profile? | `flag` or `clear` |

A null model answer is different from a model answer of `clear`. Retain the failure class so a reviewer can tell them apart.

## 4. Compute the flag

**R3. Apply two independent checks.** The current rule is `interim_domain_only`. Only a literal true value for the frozen domain check satisfies the strict profile. False or absent evidence leaves it unmet. The profile function takes no model input. The replay code passes an empty history. The four-clean-round option exists in the profile module but is inactive here.

| Admissible model answer | Domain verified | Published flag | Explanation |
| --- | --- | --- | --- |
| `flag` | No | `flag` | Both conditions hold. |
| `flag` | Yes | `clear` | The candidate meets the strict profile. |
| `clear` | Either | `clear` | The model raised no concern. |
| None | Either | `clear` | No admissible answer. Inspect the failure class. |

**Positive control.** In the 55-packet September fixture, simulate a model flag for the first XRPL candidate and the first Post Fiat candidate, and clear answers for everyone else. All four runs agree. The XRPL candidate has no recorded verification and receives the only flag. The Post Fiat candidate has a verified domain and stays clear. This demonstrates the rule. It says nothing about the truth of either identity.

The historical September run asked about institutional recognition. Treating a zero score as a flag would have selected 33 candidates, including 23 whose packets described their identities as established or likely. The current prompt asks about evidence instead. These older results cannot estimate its accuracy.

## 5. Decide whether a model answer is admissible

**R4. Check the four files.** Each owner runs the same requests twice. The CLI checks that each host record names the supplied owner, uses run indices 1 and 2 without repeats and names one provider host ID per owner. The IDs must differ between owners. A host-record problem discards the runs. The comparator requires exactly four runs split two each across two owner labels. Otherwise the round is an `outage` and no candidate can be flagged. Calling the comparator directly skips the CLI's host checks.

**R5. Compare each slot.** A slot is a numbered position in a batch of 32 requests. The comparator uses the first result matching that slot in each file. It records the first missing result or stale request hash it observes. Outage takes precedence. For a complete slot with matching requests, it compares the pair of raw response content and finish reason across the four runs, then validates the common response.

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

With 55 packets, slots 0–31 fill batch 0. Slots 32–54 and nine pads fill batch 1. Change one run's slot 55 to `{"pad":false}`. The 23 otherwise valid candidates in batch 1 become divergent and clear. Batch 0 stays unchanged. Make that edit in all four runs instead and the pad is invalid. The same 23 candidates lose their classifications, but that edit alone leaves `replay_unreliable` false. This field reports divergence, so it cannot serve as a general health check.

## 6. Rebuild the requests and verify the inputs

**R7. Check the expected hashes.** A pin is a digest recorded in advance. A newly supplied digest cannot authenticate the publisher of the data that accompanies it. Compare the round's independently retained manifest section with `manifest_section()`. A mismatch or changed deterministic file makes every candidate stale.

The execution profile fixes `Qwen/Qwen3.8-27B-FP8` revision `017b9c7af6b5689d5dd426a76e0bc077eb5ca20a`, the runtime image, deterministic settings, seed 438916795, temperature 0, top-p 1 and thinking disabled. The limit is 2,048 output tokens for scoring and 64 for padding. The host runner checks the prompt, schema and rebuilt request rows. Its own file hash is outside the manifest.

| Input | Expected SHA-256 |
| --- | --- |
| `prompt_v1.txt`, exact bytes | `e5a62a6db15443cea8dbb8b1c048309f10d4e7e87c4050b946cfb9941d443f19` |
| Response schema, canonical JSON | `2e383bc3057b1ce7f9a66f351286640470645893c57be8e2a8addc6825b8a609` |
| Execution profile, canonical JSON | `2b16e2472fea4e3cefad3484cb9791ad5558785eb912e6ed48843e5aed774b56` |
| v3 sub-scorer | `f71f29ddf00c3825447fc19034340d4ef714b9668345c51e6872586a844c5dc5` |
| Rust entry profile | `dd98970b92d284cace99efbc4992e1025600d04a74a045d45966576fed44c83f` |
| Python entry profile | `18191847385dc2f52b9479e9a6e822b43e4866b6570704e8239b47f594bcff00` |

**R8. Reconstruct the byte sequence.** Canonical JSON here means Python `json.dumps` with sorted keys, ASCII escapes and separators `(",", ":")`, encoded in UTF-8.

1. Sort packets by validator ID. Check SHA-256 over each packet's UTF-8 text. A mismatch raises `ValueError` before comparison. No new report is produced.
2. Hash the concatenated lines `network|validator_id|packet_sha256`, each ending with one LF, for the packet-set digest. Check that the packet set was frozen by the input cutoff. The library checks membership only when given `frozen_packet_set`. The CLI omits that argument, so review the freeze independently.
3. Hash each canonical request body. After padding, hash the canonical list of all request rows for `requests_sha256`. Round 28 has 20 real slots and 12 pads. Its expected digest is `37f4704665edd8a3180901d5857d8c516ba64bf57326e1576b30776fea91f2d4`. Hashing the indented CLI output file gives different bytes.

## 7. Reconcile the two reports

**R9. Join slots to candidates.** Both reports use canonical JSON followed by one LF and require `"shadow_only": true`.

- `admissibility.json` (`postfiat.identity_flag.admissibility.v1`) lists slots in numeric order, including pads. Inspect request and response digests, status, `outage` and `pins_stale`.
- `flags.json` (`postfiat.identity_flag.v1`) lists candidates by validator ID. A candidate without a slot gets `missing`, even during an outage. A stale manifest overrides all candidate classes. A packet outside a supplied frozen set overrides only its own candidate. Only an admissible candidate retains a model answer, citations and reasons.

Verify that the eight class counts sum to the candidate count. Exclude padding. For round 28 with valid simulated answers of `flag` throughout, expect 20 admissible, 41 missing, 61 clear, zero flagged. If the manifest differs, expect 61 stale and the same zero flags. The second report alone cannot explain which slot comparison first failed.

**R10. Keep the result advisory.** The entry-profile simulator returns `none` for an absent or unusable artifact, mismatched pins, a missing or duplicate operator or an unknown flag value. Both `none` and `clear` select the standard profile. A flag selects the strict profile and can show a new seat as withheld in simulation. An incumbent keeps its seat. Recompute every round, including after an outage. The replay package raises `ShadowOnlyViolation` on binding use.

## 8. Rule → code → test

Reproduce the examples from the repository root. The tests use simulated model replies and require no GPU.

```bash
python3 -m pytest -q benchmarks/ai-governance/identity-flag-20261023 python/tests/test_validator_entry_profile.py
python3 benchmarks/ai-governance/identity-flag-20261023/build_fixtures.py --check
```

In the first five rows, paths are relative to `benchmarks/ai-governance/identity-flag-20261023/`. Unqualified functions belong to `identity_flag_pipeline.py` and tests to `test_identity_flag_pipeline.py`.

| Rules | Implementation | Regression case |
| --- | --- | --- |
| R1–R3 | `strict_profile_met`, `build_flags` | `test_flag_requires_model_flag_and_unmet_strict_profile`, `test_admissibility_cli_writes_both_artifacts` |
| R4 | `admissibility.py` · `run_file_problems` | `test_run_host.py` · `test_same_provider_host_id_across_owners_is_an_outage` |
| R5–R6 | `compare_runs`, `check_response` | `test_padding_divergence_yields_no_flag_for_its_batch`, `test_wrong_packet_echo_yields_no_flag` |
| R7–R8 | `manifest_section`, `build_requests`, `run_host.py` · `verify_requests` | `test_stale_profile_pin_yields_zero_flags`, `test_builder_emits_identical_request_bytes_on_two_runs` |
| R9–R10 | `artifact_bytes`, `require_shadow`, `binding_flag_input` | `test_flags_artifact_is_canonical_and_sorted`, `test_shadow_only_guard_refuses_every_binding_use` |
| R10 | `python/postfiat_rpc/validator_entry_profile.py` · `resolve_flag_input`, `evaluate` | `python/tests/test_validator_entry_profile.py` · `test_missing_or_invalid_flag_input_is_no_flag` |
| R3 | `crates/consensus_cobalt/src/validator_entry_profile.rs` · `identity_flag`, `meets_strict_profile` | Sibling `validator_entry_profile_tests.rs` · `validator_entry_profile_reproduces_every_shared_fixture_byte_for_byte` |

## Appendix A. Decisions of 2026-10-23

The [locked October research specification](../archive/identity-flag-pipeline-20261023.md) records the original proposals. The [execution plan](../plans/active/z2-advisory-flag-execution-plan-20261022.md) records adoption of all ten choices. The rules above incorporate those decisions. Weekly runs require a named cost owner. Deleting the model removes its signal for the round. The files stay in the shadow workflow. The research document's proposed promotion conditions grant no current authority.

The three standards below explain why this boundary matters. A future credential decision would need separate evidence of subject and account control [1], issuer authority, validity and revocation [2], and an explicit policy for the action being authorized [3]. Unavailable credential status would leave a new grant pending. Mapping a missing packet to `clear` in this report cannot satisfy any of those requirements.

## Appendix: Academic Literature & Standards

The dates and attributions below identify the catalog entries. The ERC-3643 page also credits Tony Malghem and Luc Falempin and dates creation to 2021.

1. [Decentralized Identifiers (DIDs) v1.0](https://www.w3.org/TR/did-core/) — W3C Decentralized Identifier Working Group (2022).
2. [Verifiable Credentials Data Model v2.0](https://www.w3.org/TR/vc-data-model-2.0/) — W3C Verifiable Credentials Working Group (2025).
3. [ERC-3643: T-REX — Token for Regulated Exchanges](https://eips.ethereum.org/EIPS/eip-3643) — Joachim Lebrun, Kevin Thizy, Adam Boudjemaa (2023).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] DID controllers authorize keys for specific verification relationships | Require snapshot resolution and live subject control for future admission | `strict_profile_met` takes domain evidence | No DID method or controller lifecycle in the flagger |
| [2] Verifiable claims have an issuer, subject, proof and applicable validity or status constraints | Separate issuer validation from model classification | `build_flags` and `artifact_bytes` serialize shadow results | No issuer proof, credential status verification or selective disclosure |
| [3] Regulated transfers consult identity and compliance rules | Keep eligibility independent of an advisory flag | `require_shadow` and `binding_flag_input` block promotion by callers | No ERC-3643 registry, token hooks or continuous credential enforcement |
