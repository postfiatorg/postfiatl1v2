# Per-Block Post-Quantum (Binius) Proof Verification Quota v1

**Status** — Draft. Part A records existing behavior. Part B specifies changes and acceptance tests. No activation or implementation is claimed.

**Version scope** — `postfiatl1v2@c845b0632`. All source locations are repository-relative at this revision. Historical measurements retain their original workloads and formats.

**Component** — PFSH03 settlement, ordered consensus, Cobalt governance, replay, validator transport and private payment admission.

**Design goals**

- Bound one block on one core. Launch at four proofs, 640,000 charged bytes and 1,024 verification units. The protocol ceiling of 16 requires separate qualification at eight and 16. At 45.31 ms per proof, the doubled projection for 16 leaves just 50.08 ms of the 1,500 ms budget.
- Admit one atomic PQ-only payload. Charge its two or three signatures per action alongside anchored FastPay work against the default 4,096 account units. Keep each ordinary frame within 4,194,304 bytes.
- Give wallets a 32-block fee epoch, eight blocks of price protection and a 2× Exit fee ceiling. Keep local queue order, worker count and elapsed time out of consensus.

## Part A: Current Codebase State at `c845b0632`

### A.1 Wire, proof and storage limits

| Surface | Existing rule | Source |
| --- | --- | --- |
| Pool and mode | `POOL_ID = "PFT-PQ-SHIELDED-POOL-V1"`. `Mode::{Internal, Shield, Exit}` encode as 0, 1, 2. `ARCHIVE_LIMIT = 160_000`, `REQUEST_LIMIT = 1_048_576`, `INNER_LIMIT = 150_998`, `INNER_PREFIX = 14_170`. | `crates/types/src/pq_payment.rs:8-31` |
| Outer frame | `PFPQ\x01`, 72-byte prefix. Profile 2 for issued spends, 1 otherwise. Shield appends account ID, sequence, public key and signature, adding `20 + 8 + 1,952 + 3,309 = 5,289` bytes. Only issued Shield has a nonzero public fee. | `crates/types/src/pq_payment.rs:69-90`, `crates/types/src/pq_payment.rs:157-207` |
| Inner frame | `PFSH03\0\0`. Little-endian mint, exit and fee at offsets 56, 64 and 104. Two 1,670-byte envelopes end at 3,644. Two keys end at 7,548. Two signatures and a four-byte nonzero proof length bring the prefix to 14,170. At most 136,828 proof bytes. | `crates/types/src/pq_payment.rs:10-18`, `crates/types/src/pq_payment.rs:208-233` |
| Tree | `PQ_DEPTH = 24`, `PQ_CAPACITY = 2^24 = 16,777,216` leaves, `PQ_WINDOW = 256` roots. Two outputs per append. Anchor, serial, commitment, reserve and epoch checks precede publication. | `crates/types/src/pq_tree.rs:11-13`, `crates/types/src/pq_tree.rs:213-260`, `crates/types/src/pq_tree.rs:270-287` |
| Verifier | `initialize` warms field tables and row layout. `verify_payment` uses `VerificationContext::StandaloneFixture`. `VerifyError` has `Encoding`, `InvalidPublicFlow` and `InvalidProof`. `l1_public_statement` parses public inputs without proving validity. | `crates/privacy_binius/src/lib.rs:7-56` |
| L1 authentication | `verify_l1` delegates to `verify_l1_abortable`. Check cancellation, parse, check Shield address and outer ML-DSA-65 signature, bind chain context, verify both spend authorizations, then verify the Binius PCS. | `crates/privacy_binius/src/lib.rs:61-99`, `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:77-82` |
| Archive | `BatchArchiveEntry::pq_archived_payment_bytes` serializes a one-payment detached reference, adding one separator per payment for a multi-action batch. `compact_pq_with_framing` checks canonical JSON and detaches bodies by digest. `checked_archive_size` bounds each checked sum at 160,000. | `crates/types/src/core_chain.rs:1390-1432`, `crates/types/src/core_chain.rs:1434-1487`, `crates/types/src/pq_payment.rs:277-282` |
| Rehearsal | `PQ_REHEARSAL_PROOFS = 4`, `PQ_REHEARSAL_BYTES = 4 × ARCHIVE_LIMIT = 640,000`. `PQ_REHEARSAL_ARCHIVE_OVERHEAD = 334` covers 238 bytes of storage framing and a 96-byte key. `PQ_REHEARSAL_MIN_FEE = 1`. | `crates/types/src/shielded_bridge_governance.rs:218-227` |

The integration plan records PFSH02 and `4 × 149,130 = 596,520` bytes (`docs/specs/pq-private-payments-integration.md:1-7`, `docs/specs/pq-private-payments-integration.md:294-301`, `docs/specs/pq-private-payments-integration.md:356-359`, `tools/pft-binius-shielded-pq/README.md:51`). PFSH03 raises the per-payment ceiling by 10,870 bytes and the block allocation by 43,480. Use the code's 640,000 for replay at this revision. The old table documents the rehearsal.

**Exact byte accounting.** For a canonical atomic batch with a 96-character ID, let `k` be the number of payments and `b_i` the raw body lengths. The detached single-reference serialization is 408 bytes, including the escaped newline and quotes. Thus `a_i = b_i + 408 + [k > 1] + 334`. A maximum-length Shield body is `72 + 5,289 + 150,998 = 156,359` bytes. Four charge at most `4 × 157,102 = 628,408`. The difference from 640,000 is unused allocation. These are structural bounds, independent of whether a valid proof reaches the longest encoding. See `crates/types/src/core_chain.rs:1306-1327` and `crates/node/src/consensus_artifacts.rs:2184-2206`.

**JSON boundary.** `read_shielded_action_batch_file` checks `REQUEST_LIMIT` for batches containing PQ. The CLI also checks serialized submission parameters (`crates/node/src/consensus_artifacts.rs:2437-2448`, `crates/node/src/private_action_rpc.rs:382-403`). Padded Base64 costs `4 × ceil(b_i / 3)`. At the loose 160,000-byte allocation that gives 213,336 bytes each, 853,344 for four and 1,066,680 for five before JSON. At the actual Shield bound it gives 208,480. Compact atomic JSON costs `137 + Σ(35 + 4 × ceil(b_i / 3))` bytes with a 96-character batch ID. Five fit in 1,042,712 bytes. Whitespace, escaping and outer envelopes consume headroom. Only four fit under the loose bound. The count gate independently enforces four. See `crates/types/src/pq_payment.rs:248-275`, `crates/types/src/shielded_bridge_governance.rs:749-752`, `crates/types/src/shielded_bridge_governance.rs:779-791`, `crates/node/src/consensus_artifacts.rs:4390-4406` and `crates/crypto_provider/src/lib.rs:246-255`.

### A.2 Governance, fees and adjacent budgets

| Surface | Existing rule | Source |
| --- | --- | --- |
| Domain and schedule | `PQ_REHEARSAL_V1` names `pq_payment_rehearsal_v1`. `PQ_REHEARSAL_FEE_PREFIX` adds `:fee:` and a canonical positive decimal `u64`. `pq_rehearsal_domain` pins chain and genesis for `postfiat-pfsh02-m1-disposable` and `postfiat-wan-devnet-2`. | `crates/types/src/shielded_bridge_governance.rs:164`, `crates/types/src/shielded_bridge_governance.rs:181-215` |
| Pause and freeze | `GovernanceState::pq_fee_schedule_in_force` persists across pauses. `pq_rehearsal_active` is false during an ordinary pause. `pq_rehearsal_mode_allowed` still permits `Mode::Exit` if `pq_ever_activated_by` is true and `pq_exit_frozen_at` is false. `PQ_EXIT_FREEZE_UNTIL_V1` is inclusive through its nonzero end height. `MAX_PQ_EXIT_FREEZE_BLOCKS = 604_800` past inclusion. `pq_exit_freeze_quorum(n) = min(n, floor(5n/6)+1)` for positive n. | `crates/types/src/shielded_bridge_governance.rs:165-179`, `crates/types/src/shielded_bridge_governance.rs:2184-2202`, `crates/types/src/shielded_bridge_governance.rs:2246-2325` |
| Fees | `fee_terms` uses an inner PFT minimum for native modes and a public PFT minimum for issued Shield. Issued Internal and Exit require exact inner source-series atoms. `pq_issued_fee_for_mode` recovers the last active fee for a paused Exit. `private_pool_snapshot` quotes the Exit lookup. | `crates/node/src/pq_payment_actions.rs:229-255`, `crates/types/src/shielded_bridge_governance.rs:2204-2244`, `crates/node/src/private_pool_reads.rs:504-528`, `crates/node/src/private_pool_reads.rs:637-652` |
| Account edges | `MIN_TRANSFER_FEE = 1`, `ACCOUNT_RESERVE = 10`, `TRANSFER_ACCOUNT_CREATION_FEE = 10`. `apply` calls `prepare_pq_account_debit`, which can pin a key. `prepare_pq_account_debit_pinned` requires an existing key. `check_pq_recipient` enforces destination and memo policy. Native credit adds creation cost for a new account. | `crates/execution/src/entrypoints.rs:139-143`, `crates/execution/src/entrypoints.rs:2954-3035`, `crates/node/src/pq_payment_actions.rs:344-372`, `crates/node/src/pq_payment_actions.rs:425-452` |
| Signatures | `ML_DSA_65_PUBLIC_KEY_BYTES` and `ML_DSA_65_SIGNATURE_BYTES` are 1,952 and 3,309. `ML_DSA_87_PUBLIC_KEY_BYTES` and `ML_DSA_87_SIGNATURE_BYTES` are 2,592 and 4,627. `SLH_DSA_256S_SIGNATURE_BYTES = 29_792`. | `crates/crypto_provider/src/lib.rs:26-27`, `crates/crypto_provider/src/signature.rs:32-43`, `crates/crypto_provider/src/signature/tests.rs:29-42` |
| Root accounts | `ROOT = SlhDsaSha2_256s`, `EVERYDAY = MlDsa87`, `SUCCESSOR = SlhDsaShake256s`. `ROOT_VERIFY_FEE = 128`, `DEFAULT_VERIFICATION_UNITS = 4096`. `everyday_work` charges successor 128, otherwise 1. `approval_work` charges absent 0, successor-length 128, otherwise 1. | `crates/types/src/root_accounts.rs:10-18`, `crates/types/src/root_accounts.rs:54-78` |
| FastPay | `anchored_work` sums owner work and vote count. Owner length bands cost 1, 128, 129 or 256. `BatchAccountWork` sends shielded work to `check_total` with effects. Genesis may override 4,096. `check_batch` returns early without a root account or without effects. | `crates/mempool_dag/src/lib.rs:345-355`, `crates/node/src/account_block_budget.rs:8-35`, `crates/node/src/account_block_budget.rs:82-84`, `crates/node/src/account_block_budget.rs:122-157` |
| Orchard | `ORCHARD_PROOF_MAX_BYTES = 1_048_576`, `ORCHARD_CIPHERTEXT_MAX_BYTES = 4096`, `DEFAULT_MAX_ORCHARD_ACTIONS = 8`. `ORCHARD_FEE_BURN_MIN_FEE = 2`, `ORCHARD_FEE_BURN_BYTE_QUANTUM = 1_048_576`. `DEFAULT_ORCHARD_VERIFIER_MAX_CONCURRENCY = 1`, `DEFAULT_ORCHARD_VERIFIER_TIMEOUT_MS = 30_000`. | `crates/privacy_orchard/src/types.rs:16-17`, `crates/privacy_orchard/src/verify.rs:57`, `crates/node/src/lifecycle_queries.rs:67-71` |
| Policy precedent | `ORCHARD_OPERATOR_POLICY_REPORT_SCHEMA` and `ORCHARD_FEE_RESOURCE_POLICY_REPORT_SCHEMA` identify `postfiat-orchard-operator-policy-v1` and `postfiat-orchard-fee-resource-policy-v1`. `orchard_operator_policy`, `orchard_fee_resource_policy` and `validate_orchard_operator_policy_options` expose and check options. | `crates/node/src/lifecycle_queries.rs:56-58`, `crates/node/src/orchard_policy_actions.rs:55-66`, `crates/node/src/orchard_policy_actions.rs:126-145`, `crates/node/src/orchard_policy_actions.rs:461-475`, `crates/node/src/main_parts/runtime_helpers.rs:978-979` |
| Loop | `DEFAULT_LOOP_ROUND_TIMEOUT_MS = 15_000`, `DEFAULT_VIEW_TIMEOUT_MS = 30_000`, `DEFAULT_MAX_VIEW_TIMEOUT_MS = 300_000`. `DEFAULT_MAX_BLOCK_BYTES = 2_000_000`, `MAX_VALIDATOR_LOOP_BLOCK_BYTES = 3_000_000`, `MAX_NODE_TRANSPORT_FRAME_BYTES = 4 × 1024 × 1024`. | `crates/node/src/validator_loop.rs:46-49`, `crates/node/src/validator_loop.rs:95-98`, `crates/node/src/validator_loop.rs:161-163`, `crates/node/src/lib.rs:326-327` |
| Transport | Ordinary certified JSON embeds both strings. The outbox checks component lengths separately. Fresh embedded batch policy has exceptions for verified recovery paths. A separate validator profile can select 64 MiB blocks and 128 MiB frames. | `crates/node/src/transport_protocol.rs:1145-1183`, `crates/node/src/transport_cli.rs:2166-2178`, `crates/node/src/transport_runtime.rs:4408-4442`, `crates/types/src/validator_profile.rs:13-19` |

Cobalt checks domain, kind, value, lifecycle and support, including elevated freeze support (`crates/consensus_cobalt/src/internal_validation.rs:1501-1558`, `crates/consensus_cobalt/src/internal_validation.rs:1750-1756`, `crates/consensus_cobalt/src/internal_validation.rs:1788-1794`, `crates/consensus_cobalt/src/internal_validation.rs:1931`, `crates/consensus_cobalt/src/internal_validation.rs:1949-1955`, `crates/consensus_cobalt/src/internal_validation.rs:1990-1999`). The node requires a registry quorum for fee governance and bare changes under an existing fee schedule, checks signatures, freeze threshold and duration, and rejects a bare nonzero replacement once priced (`crates/node/src/consensus_artifacts.rs:3831-3843`, `crates/node/src/consensus_artifacts.rs:4108-4129`, `crates/node/src/consensus_artifacts.rs:4151-4175`, `crates/node/src/consensus_artifacts.rs:4184-4211`, `crates/node/src/consensus_artifacts.rs:5016-5034`, `crates/node/src/execution_actions.rs:2363-2392`).

### A.3 Where a payment is checked

| Path | Order at this revision | Source |
| --- | --- | --- |
| Construction and meter | `atomic_action_limit` returns four for all-PQ, three otherwise. The atomic file combiner also caps sources at four. `check_pq_block` traverses the whole iterator, checks owner, domain, mode, conditional atomicity, proof count, archive charge and fee. | `crates/node/src/consensus_artifacts.rs:2060-2081`, `crates/node/src/consensus_artifacts.rs:2099-2135`, `crates/node/src/consensus_artifacts.rs:2138-2217`, `crates/node/src/shielded_batch_actions.rs:392-402` |
| Proposal | Build effects, resolve candidate height and due updates, run `check_pq_block`, `precheck_batch`, `verify_shielded_action_batch_id` and `execute_ordered_shielded_block`. | `crates/node/src/mempool_proposals.rs:5444-5451`, `crates/node/src/mempool_proposals.rs:5709-5759` |
| Vote | `block_vote_target_with_timings` rebuilds the ordered proposal with supplied effects and compares it. Transport also has a profile precommit path using a prepare lock and QC. Prepare and precommit have distinct signing branches. | `crates/node/src/block_finality.rs:4831-4844`, `crates/node/src/block_finality.rs:4889-4910`, `crates/node/src/transport_runtime.rs:4554-4573`, `crates/node/src/transport_runtime.rs:4650-4708` |
| Commit | Check PQ and batch ID before the ordered commit lock and again at the locked height. Execute with effects. `execute_shielded_batch_actions` exempts isolated atomic PQ from Orchard pause. Only atomic PQ invokes `apply`. A non-atomic attempt produces `pq_settlement_inactive`. | `crates/node/src/shielded_batch_actions.rs:1580-1608`, `crates/node/src/shielded_batch_actions.rs:1642-1646`, `crates/node/src/execution_actions.rs:5274-5308`, `crates/node/src/execution_actions.rs:5348-5415`, `crates/node/src/execution_actions.rs:5449-5512` |
| Certificate and state replay | Certificate history uses `check_pq_block` and `verify_archived_payload` including account work and ID. State replay calls the meter and `verify_development_pq_payments`, then ordered execution with a historical atomicity switch. | `crates/node/src/block_replay_wallet.rs:384-406`, `crates/node/src/block_replay_wallet.rs:683-693`, `crates/node/src/block_replay_wallet.rs:4268-4302` |
| RPC | `run_rpc_serve_private_action` refuses submission with a live validator loop. `reserve_private_attempt` counts peer and total attempts before child dispatch. `private_action_submit` checks intent, action hash, reservations, singleton batch, pool precheck, simulation and tip stability before writing. | `crates/node/src/private_action_rpc.rs:131-196`, `crates/node/src/private_action_admission.rs:777-827`, `crates/node/src/private_action_admission.rs:842-960`, `crates/node/src/shielded_batch_actions.rs:533-546` |
| Pool and proof | `precheck_batch` appends public pairs to a clone for atomic PQ and defers malformed inputs. `prepare_pair` stages an append and calls `verify_statement`. `verify_shielded_action_batch_id` calls proof verification before the final atomic shape and ID checks. | `crates/node/src/pq_pool_state.rs:9-55`, `crates/node/src/consensus_artifacts.rs:2346-2380` |
| Concurrency | `verify_development_pq_payments` repeats the four-proof guard, checks destinations, uses `verify_statement` for one payment and `std::thread::scope` with `verify_statement_abortable` and shared `AtomicBool` for several. The first helper selects admission, the second consensus. `VERIFIED` caches 16 successes FIFO by chain, genesis, protocol and digest. | `crates/node/src/consensus_artifacts.rs:2219-2316`, `crates/node/src/pq_payment_actions.rs:20-58`, `crates/node/src/pq_payment_actions.rs:77-132` |

`PRIVATE_ACTION_MAX_JSON_BYTES = 1 MiB`, `MAX_PENDING_BYTES = 8 MiB` and `PQ_QUEUE_LIFETIME_BLOCKS = 64`. `pq_reservation` binds the unsigned statement and keys for two serials, two outputs and an optional payer sequence. The pending charge includes both action and batch JSON. `PrivateActionAdmissionStore` indexes conflicts and the service selects a single oldest queued record. Ambiguous dispatch requires reconciliation (`crates/node/src/private_action_admission.rs:19`, `crates/node/src/private_action_admission.rs:262-306`, `crates/node/src/private_action_admission.rs:463-493`, `crates/node/src/private_action_admission.rs:953-960`, `crates/node/src/private_action_admission.rs:1191-1260`, `crates/node/src/private_action_admission.rs:1290-1304`, `crates/node/src/private_action_admission.rs:1343-1381`).

### A.4 Measurement record

Depth 24 and capacity 16,777,216 are also recorded in `tools/pft-binius-shielded-pq/math_bounds.json:2-8`. The following samples have different scopes. All times are milliseconds unless marked otherwise.

| Workload | Recorded result | Source |
| --- | --- | --- |
| Standalone frozen last leaf | 138,364 bytes, Rust 20.58, Go 30.61 | `tools/pft-binius-shielded-pq/README.md:33-49` |
| Ten trials, one Rayon thread | Prove median 24,618.414276. One-core verify median 20.888268, maximum 31.976607 rounded. | `tools/pft-binius-shielded-pq/rust_1core_bench.json:2-13` |
| Ten trials, 16 Rayon threads | Prove median 2,711.074556 rounded. `verify_1c_ms_med` 20.861469, maximum 21.492005. The verification field still measures one core. | `tools/pft-binius-shielded-pq/bench_results.json:2-13` |
| M5, one accepted, warm and cold, both assets | Single-core medians 24.08–24.73 accelerated and 36.38–38.17 portable. Cold maxima across outcomes 40.25 accelerated (issued rejection) and 45.31 portable (issued acceptance). | `docs/specs/pq-private-payments-integration.md:330-345` |
| M5, four actions | Portable cold accepted PFT median / p95 / maximum 144.14 / 160.44 / 172.26. Accelerated warm rejected issued maximum 169.61. Six-validator four-proof round 1,034.87 including certification and persistence. | `docs/specs/pq-private-payments-integration.md:342-347`, `docs/specs/pq-private-payments-integration.md:356-359` |
| M5, peak RSS | Accelerated simulation CLI 16,532 KiB for one and 18,196 KiB for four. Whole tests including prover and eviction buffer 658,980 accelerated and 658,476 portable KiB. | `docs/specs/pq-private-payments-integration.md:349-354` |

The harness measures 21 samples per cell after clearing the proof cache, with 1,024 unrelated pairs and a 128 MiB cold sweep. It takes the first Shield or the sequence Shield, Internal, Exit, Exit (`crates/node/src/tests/pq_payment_accounting.rs:539-558`, `crates/node/src/tests/pq_payment_activation.rs:315-330`, `crates/node/src/tests/pq_payment_activation.rs:372-428`). Under load the historical portable maximum reached 129.47 ms. Later qualification still recorded 55.32 ms against a 50 ms target (`docs/specs/pq-private-payments-integration.md:361-366`, `docs/specs/pq-private-payments-integration.md:513-514`). No measured four-core speedup, isolated verifier RSS at 16, or all-Shield round follows from these samples.

`fail_fast_dos_rejects_bad_sig_bad_pow_and_aborts_siblings` flips byte 7,548, byte `14,170 + 59,860 = 74,030` and the last byte of the standalone hop in separate trials. All must return `InvalidProof`. The sorted sample at zero-based index 10 of 20 must be below 5 ms for each of the first two cases. The last-sibling time is printed without a threshold. Pre-set cancellation must return in under 1 ms (`crates/privacy_binius/src/lib.rs:186-236`). These are test assertions, not observed attack latencies.

### A.5 Hardening gaps

1. Count and archive allocations are fixed in code. Governance has no quota pair or profile weight schedule.
2. `shielded_account_work` charges Orchard funding and burns. PQ falls through to zero (`crates/node/src/consensus_artifacts.rs:2319-2344`). Shield incurs one more authentication and a payer lookup than Internal or Exit.
3. The three-action mixed atomic limit allows, for example, one Orchard and two PQ actions. Before a priced schedule, non-atomic PQ attempts still consume the four-proof budget and can fail after verification. No shared shielded work meter covers the two proof systems.
4. `CONSENSUS_VERIFIERS` and `ADMISSION_VERIFIERS` derive four and two slots from the same constant. A singleton consensus cache miss uses the admission pool. PQ lacks corresponding operator and fee-resource reports.
5. Singleton dispatch leaves three launch slots unavailable per dispatch. The minimum and exact fees in A.2 do not respond to demand.
6. Raising the count alone leaves fixed builder, verifier and JSON limits. Detached archive storage does not give the network a detached batch codec.

## Part B: Normative v1 Quota Specification (Proposed, Not Yet Implemented)

MUST, MUST NOT and SHOULD describe the proposed implementation. Interfaces introduced below are proposed unless identified as existing. A finalized parent supplies the domain, state, governance and counters for candidate height `h`. A view change at the same height consumes no additional on-chain quota.

### Notation, scope and layer summary

**Only `P` binds the proof count among the three PQ caps.** For `k` payments within the proof count cap `P`, each archive charge is at most 160,000 bytes and each weight at most 255 units. Thus `Σ a_i ≤ 160,000 × k ≤ D_cap = 160,000 × P` and `Σ pq_verify_units ≤ 255 × k ≤ 255 × P ≤ U_cap`. The account and frame budgets can still reduce what fits.

- `D_cap` is a defensive archive envelope. To bind independently, a future version would have to let governance decouple it or admit a larger format with a higher individual allowance. V1 permits neither.
- `U_cap` primarily sets the congestion target `floor(U_cap / 2)` per height. Both sum checks remain mandatory. Only isolated meter tests decouple the caps to reach `pq_block_byte_limit` and `pq_block_unit_limit`.

| Notation | Meaning |
| --- | --- |
| `H_pq_act`, `H_quota_act`, `H_codec_act`, `H_price_act` | First effective PQ pool activation in this domain, quota start, binary codec start and pricing start. `H_codec_act = H_quota_act` by definition. Pricing can start later. An unscheduled gate is closed. |
| `G_gov`, `H_incl`, `h_recv` | Subset of v1 governance amendments, their inclusion height and the finalized tip when a queue record was received, respectively. |
| `k`, `k_shield`, `n`, `n_cpu` | Payment count, Shield count, active validator count and locally available logical CPUs. As in A.1, `b_i` and `a_i` are raw and charged bytes for payment `i`. |
| `B_batch`, `L_effects`, `L_reserve`, `L_frame` | Binary batch bytes, encoded FastPay bytes, reserved metadata and header bytes, and their sum for the frame budget. |
| `S_used`, `T_target`, `F_base`, `m_bps`, `R_pq` | Epoch usage, epoch target, unscaled resource fee, applicable multiplier in basis points and wrapped post-state root. |

#### Sub-mechanism scope and layers

| Mechanism | Layer | First use and gate |
| --- | --- | --- |
| Quota and shared account meter | Consensus | At `h ≥ H_quota_act` for PQ payloads. A.2 mode eligibility and atomic activation still apply. |
| Binary batch codec and frame budget | Consensus | At `h ≥ H_codec_act` for PQ blocks. All validators derive the same lengths from the logical payload and effects. |
| Chunked detached evidence | Local Policy | On PQ links from `H_codec_act` when inline metadata exceeds its allowance. The wire rules are mandatory for delivery. Reassembled evidence still requires consensus verification. |
| State-root wrapper | Consensus | Every block from `H_price_act`, including empty blocks. |
| Epoch congestion pricing | Consensus | From `H_price_act ≥ H_quota_act`. Count every accepted height and latch after each 32nd block. |
| Bid eviction queue | Local Policy | On submission for `h ≥ H_quota_act`, including re-evaluation of pending bids at that height. |
| Multi-action packing | Local Policy | On proposal construction for `h ≥ H_quota_act`, after selecting mandatory effects. |
| Four governance kinds | Consensus | On the A.2 domains with BFT quorum active at `H_incl`. Activation kinds may precede enforcement. Parameter changes require `H_incl ≥ H_quota_act`. See B.3.4 for lead and ordering. |
| CLI reports | Local Policy | Available with the upgraded binary, including before activation. Flags reflect the next candidate height. |

#### Non-goals and rejected alternatives

V1 preserves proof formats, vote schemes, settlement authority and historical decoding. Independent Orchard and PQ maxima overflow the shared budgets (B.4.2, row 5), so v1 excludes mixed payloads. Raising the JSON limit would retain Base64 expansion. Per-block repricing can invalidate a proof while a wallet builds it (B.3.3). Queue order, measured latency and peer delivery failures cannot determine ledger validity.

### B.1 Consensus-enforced per-block proof quota (`pq_quota_v1`)

#### B.1.1 Parameters and weights

| Parameter | Launch | Hard bounds or definition |
| --- | ---: | --- |
| `max_pq_proofs_per_block`, `P` | 4 | 1 through 16. Increases above launch follow B.3.4 and B.5.3. |
| `max_pq_proof_bytes_per_block`, `D_cap` | 640,000 | `P × 160,000`, hence 160,000 through 2,560,000. No independent override. |
| `max_pq_verify_units_per_block`, `U_cap` | 1,024 | 256 through 4,096 and `U_cap ≥ 255 × P` |
| `PQ_VERIFY_UNIT_SCALE` | 10 | 10 units per reference millisecond, 100 microseconds per unit |
| `reserved_exit_proofs` | 1 | Local packing only, one when `P ≥ 2` and an eligible Exit exists, zero otherwise |
| Batch and frame | 3,000,000 and 4,194,304 bytes | Fixed v1 ceilings even on a larger transport profile |

Charge `pq_verify_units = 240 + 2 × 5 + 5 × [mode = Shield]`. The depth-24 PFSH03 PCS, parse, statement and append receive 24 reference ms, leaving `24 − 20.888268 = 3.111732` ms over the standalone median. Allocate 0.5 ms per spend authentication and another 0.5 ms for depositor authentication and lookup. These are accounting weights calibrated against the 24.73 ms M5 median. The measurements do not isolate signature time. No floating-point operation or clock enters validity.

| Mode | PCS and context | Spend | Depositor | PQ units | Account units |
| --- | ---: | ---: | ---: | ---: | ---: |
| Internal | 240 | 10 | 0 | 250 | 2 |
| Exit | 240 | 10 | 0 | 250 | 2 |
| Shield | 240 | 10 | 5 | 255 | 3 |

Thus `4 × 255 = 1,020 ≤ 1,024` and `16 × 255 = 4,080 ≤ 4,096`. The coupling intentionally makes the unit check redundant for valid v1 profiles. Future circuits MUST receive an explicit versioned weight before acceptance. Unknown profiles fail closed.

Budget one tenth of the 15,000 ms round for a full PQ pass with a 2× allowance for variability. That leaves 13,500 ms for effects, votes, propagation, persistence and scheduling, which must still pass the combined test in B.5.3. The resulting 1,500 ms is also one twentieth of the 30,000 ms Orchard verifier timeout. That operator timeout spans two rounds and would permit a single verification to miss the voting deadline. It is a cross-check on scale only.

For a serial cost of `t_ms` per action, the planning count is `floor(1,500 / (2 × t_ms))`. Applying the same formula to each A.4 observation gives the following sensitivity.

| Portable observation | Planning count | Four proofs with 2× allowance | 16 proofs with 2× allowance |
| --- | ---: | ---: | ---: |
| Pinned maximum, 45.31 ms | `floor(1,500 / 90.62) = 16` | 362.48 ms | 1,449.92 ms |
| Later pinned run, 55.32 ms | `floor(1,500 / 110.64) = 13` | 442.56 ms | 1,770.24 ms |
| Shared host under load, 129.47 ms | `floor(1,500 / 258.94) = 5` | 1,035.76 ms | 4,143.04 ms |

At 45.31 ms per proof, 16 proofs leave only 50.08 ms and 17 require 1,540.54 ms. At 129.47 ms, 16 proofs require 2,071.52 ms before doubling. The launch default `P = 4` leaves 464.24 ms even after doubling the under-load estimate. Neither slower run passes the separate 50 ms single-action gate. **16 is a protocol hard ceiling.** Governance MUST qualify each step `4 → 8 → 16` with measured multi-core block verification p95 and p99 under live consensus load before raising `P` (B.5.3). The projections do not qualify any host.

#### B.1.2 One atomic payload and two meters

If any action is `PqPaymentV1`, the entire ordered payload MUST consist of exactly one nonempty `ShieldedActionBatch`, `atomic == true`, containing only `PqPaymentV1`. Forbid every Orchard variant, fixture, legacy action and second batch. Preserve the independent pool and atomic activation checks. FastPay pre-state effects remain eligible outside the payload. Blocks without PQ retain their existing payload checks. From `H_price_act` they still advance the target and commit the B.3.3 pricing root.

Use one height-aware entry point. The Rust interface below is schematic. The pseudocode fixes check order. `PqValidationView` holds the immutable parent, candidate height, active validator set, scheduled limits, fee state and ordered effects. `PqError` carries a B.3 code. All meter additions, multiplications and size conversions MUST be checked `u64` operations.

```rust
struct PqBlockQuota {
    max_pq_proofs_per_block: u64,
    max_pq_proof_bytes_per_block: u64,
    max_pq_verify_units_per_block: u64,
}

#[derive(Default)]
struct PqBlockMeter {
    proofs: u64,
    archived_bytes: u64,
    pq_verify_units: u64,
    account_units: u64,
    transport_bytes: u64,
}

fn check_pq_block_v1(
    view: &PqValidationView<'_>,
    batches: &[ShieldedActionBatch],
) -> Result<PqBlockMeter, PqError>
```

```text
Bound input lengths before allocation. Decode once and reject trailing bytes.
If no PQ occurs, run existing payload checks and return a zero meter to the caller.
Require one batch, atomic, exclusively PQ, in that order.
Check count <= P, canonical batch ID, domain and atomic activation.
For each action in wire order:
    parse parts, check mode eligibility and destination policy
    logical = pq_archived_payment_bytes(id, hex96, true, count > 1,
                                        {"pq_body_v1": hex96}, body_len)
    charge = checked_archive_size(logical, 334)
    auth_count = 2 + integer(mode == Shield)
    proofs += 1
    archived_bytes += charge
    pq_verify_units += 240 + 5 * auth_count
    account_units += auth_count
    require archived_bytes <= D_cap, then pq_verify_units <= U_cap
    check asset, fee terms and minimum at this height
L_frame = B_batch + L_effects + L_reserve
transport_bytes = L_frame
require B_batch <= 3,000,000 and transport_bytes <= 4,194,304
require check_total(genesis, anchored_work(effects), account_units)
return meter
```

`hex96` is 96 ASCII zeroes for length calculation only. Validate actual digests and the existing `postfiat.shielded_action_batch.atomic.v2` ID over reconstructed ordered actions (`crates/node/src/consensus_artifacts.rs:2129-2135`). Charge all bodies, including duplicates and cache hits. Extend `shielded_account_work` to take the height-selected rules and return a checked result. Reuse its sum exactly once as the payload argument to `account_block_budget::check_total`. Preflight checked owner-plus-vote and combined sums before the existing saturating helpers. Run even with empty effects or absent root configuration. Respect the genesis limit. At the default a full launch batch leaves `4,096 − 12 = 4,084` units for effects, and 16 Shields leave 4,048.

Move the effect work and size checks ahead of any effect signature verification. Retain mandatory effect selection and reconciliation (`crates/node/src/account_block_budget.rs:187-246`). Before proof work, run a strict public-input parse and ordered pool precheck, including A.1 tree conditions. Check effects against the parent and stage all account operations in the existing authority order. Verify each distinct body once per validation pass and pin successful statements through execution. Recheck state-dependent predicates during `execute_ordered_shielded_block`. Require every PQ receipt accepted before publishing any staged mutation. Worker cancellation may follow a definite cryptographic failure. Map verifier results by B.3.5, independent of worker completion order. Panic, missing local data and resource failure yield no vote and no validity judgment.

Replace every fixed PQ count guard in A.3, including singleton construction, file combination, simulation and ID verification. Proposal, prepare, precommit, locked reproposal, finality commit, follower catch-up, certificate verification and state replay MUST use the same meter. Before signing or committing, reuse a completed check only for identical chain, genesis, protocol, height, parent hash and state root, ordered payload hash, effects digest and proposal target with unchanged applicable rules. A prepare QC alone cannot substitute for local validation. Recheck the parent under the commit lock. Discard the staged result on a parent change. Replay reconstructs the same inputs from history. No candidate counter survives a failed attempt.

**Exclusion is final for v1.** For comparison only, a v2 meter charging 1,000 units per Halo2 bundle would require `250 × (k − k_shield) + 255 × k_shield + 1,000 × k_orchard ≤ U_cap`, where `k_orchard` counts Halo2 bundles. One bundle plus one Internal costs 1,250 and fails at launch. Three bundles plus four Shields cost 4,020 and fit 4,096. V1 rejects both combinations at every `U_cap`. The 1,000-unit illustration gives 100 reference ms against an 80 ms cached median for **two** Orchard actions (`docs/evidence/performance-methodology.md:25`). It cannot bound an eight-action bundle.

#### B.1.3 Detached transport and deterministic frame allowance

From `H_codec_act`, validators MUST use the binary batch for PQ proposals, vote requests, certified delivery and catch-up. Preserve the 1 MiB public JSON limit. A local JSON import may contain at most four actions and MUST pass the existing byte check. For `P > 4` the combiner, receiver and replay importer MUST support binary directly. Never route expanded batches through the JSON file gate.

- The batch begins with ASCII `PQB1` and a little-endian `u32` count, followed by that many pairs of a little-endian `u32` length and raw `PqPayment::bytes()` (`crates/types/src/pq_payment.rs:148-154`). Atomicity and kind are implicit. Its length is `B_batch = 8 + Σ(4 + b_i)` bytes. Require count 1 through `P` and each length 1 through 160,000 before slicing. Reject truncation, noncanonical bodies, extra bytes and mismatched identity. Expand to the same compact JSON **in memory** for existing hashes and detached archive references. Never hash the transport wrapper as the logical batch.
- `L_effects` is zero for no effects. Otherwise it is the length of the single compact `serde_json::to_vec` encoding of the ordered typed FastPay effects vector. Reserve `L_reserve = 65,536 + 42,000 × n` bytes for ordinary metadata, the header and three votes per active validator under B.4. Use the full roster even when a certificate carries only quorum. Before proof work require `L_frame = B_batch + L_effects + L_reserve ≤ 4,194,304`. Count effects exactly once.
- **FastPay takes precedence.** The proposer MUST reserve the entire mandatory `L_effects` before packing even a reserved Exit. If `L_reserve + L_effects` exceeds the frame limit, no PQ fits. Otherwise cap the candidate batch at `min(3,000,000, 4,194,304 − L_reserve − L_effects)` bytes. Reduce the PQ count as necessary. If no eligible singleton fits, defer PQ and propose a non-PQ block carrying the required effects under its own rules. Never omit an obligatory effect to reach `P`.
- Normal frame layout is `PQF1` followed by three little-endian `u32` lengths for batch, effects and metadata, then those byte strings in order. Metadata is the compact UTF-8 envelope specified below. Restore the original message before checking its authentication. Reject duplicate keys, inconsistent copies, missing required fields or trailing data. Include the 16-byte header in `L_reserve`. Measure the actual complete frame, including signatures, certificates, late votes and timeout evidence. Enforce both `16 + metadata_len ≤ L_reserve` and the 4 MiB limit. Send `PQF1` without Base64 encoding.
- If `16 + metadata_len > L_reserve`, the sender MUST detach the metadata, including certificate or view-change evidence. Detachment never increases the batch or effects budget. Use `PQD1` in place of `PQF1` with metadata replaced by the 48-byte SHA-384 of the exact metadata bytes and their little-endian `u32` length. Send consecutive `PQC1` frames containing that digest, a zero-based little-endian `u32` index and up to `4,194,304 − 56 = 4,194,248` data bytes. Fill every nonfinal chunk. The receiver MUST limit metadata to 134,217,728 bytes (the profile frame ceiling), accept chunks in order from an authenticated peer and stream them to bounded storage. Expire incomplete assemblies after 30,000 ms. Reject conflicting lengths, digest mismatch, gaps, surplus bytes or unsigned substitution. Require full reassembly and all ordinary certificate checks before voting or applying. Require a single outstanding assembly per peer across heights. The receiver derives each chunk length from the declared total and index. A malformed delivery rejects that message only. Request retransmission for missing evidence. Never invalidate an otherwise valid finalized block because a particular representation was oversized.
- The local 2,000,000-byte default limits proposal construction only. Above it, producers MUST configure `--max-block-bytes` at least as high as the intended `B_batch`, up to 3,000,000. Validators MUST accept the protocol allowance independent of that flag. Check typed byte lengths before any legacy escaped-JSON or proposal-file policy. A 16-Shield binary batch needs at most 2,501,816 bytes.

**Envelope mapping.** The sender MUST start with compact typed JSON in declaration order. Only the transport metadata may use the null placeholder below. The original Rust batch fields require strings.

| Delivery and envelope | Replace with JSON `null` | Extract `fastpay_pre_state_effects` from | Encode the emptied container as |
| --- | --- | --- | --- |
| Certified delivery or catch-up, `TransportBatchEnvelope` | `payload_json` | Required `certificate_json` parsed as `BlockCertificateFile` | Compact JSON inside a string |
| Proposal request, `TransportBlockProposalRequestEnvelope` | `batch_json` | `expected_proposal` of type `BlockProposalFile` | A JSON object |
| Vote request, `TransportBlockVoteRequestEnvelope` | `batch_json` | `proposal_json` parsed as `BlockProposalFile` | Compact JSON inside a string |

1. Move the ordered effects vector to the effects segment. An absent vector means empty and MUST occupy zero segment bytes. Serialize the emptied container with `fastpay_pre_state_effects` omitted. Preserve every other field, including topology, authentication, target, timeout evidence and frame descriptor.
2. The receiver MUST reject a missing placeholder, duplicate effects, wrong container type or missing required container. Restore the canonical compact batch string from `PQB1` and reinsert the decoded effects in the indicated container, retaining empty-field omission. Re-encode the mapping and require byte equality for batch, effects and metadata before checking the original authenticated message.
3. Both inline and detached delivery MUST use the same mapping. Write self-delimiting binary frames without the JSON writer's trailing LF.

See `crates/node/src/transport_cli.rs:188-226`, `crates/node/src/transport_cli.rs:255-269`, `crates/node/src/node_types.rs:4311-4347`, `crates/node/src/node_types.rs:4357-4377`, `crates/node/src/consensus_artifacts_compact.rs:365-370`, `crates/node/src/transport_runtime.rs:4518-4522` and `crates/node/src/transport_protocol.rs:1434-1447`.

### B.2 Consensus quota and local operator policy

| Layer | Inputs and authority | Effect |
| --- | --- | --- |
| Consensus | Finalized parent, candidate bytes, authenticated effects, height, governance, pricing counters | Identical block validity, receipts and post-state root for every implementation |
| Local Policy | CPU availability, local flags, cache, queue, RPC limits, monotonic timers | Scheduling, observability, submission refusal and proposal selection only. Never a block predicate or state-root input. |

Let `n_cpu` be the count from `std::thread::available_parallelism()`, falling back to 1. Divide integers down. Parse unsigned decimal flags, rejecting duplicates, overflow, zero and out-of-range overrides at startup with `pq_policy_invalid` and exit status 2. Recompute defaults at each effective quota change. Clamp previously valid explicit concurrency settings down to the new maximum and restore them when capacity returns. Existing jobs drain before admitting more work.

| Flag | Default | Inclusive bounds |
| --- | --- | --- |
| `--pq-consensus-max-verifiers` | `max(1, min(n_cpu/2, P))` | 1 to `P` |
| `--pq-admission-max-verifiers` | `min(2, max(1, n_cpu/4), max(1, P/2))` | 1 to `max(1, P/2)` |
| `--pq-admission-verifier-timeout-ms` | 5,000, one third of a round | 500 to 30,000 |
| `--pq-consensus-watchdog-warn-ms` | 1,500, one tenth of a round | 1 to 15,000 |

The 5,000 ms admission deadline leaves two thirds of a nominal round for cancellation, client recovery and a fresh submission. A worker may still be draining after the deadline. The 1,500 ms watchdog flags consumption of the entire PQ allocation while the rest of the round is still available for recovery. Neither timer decides validity.

Pass an explicit work class through all helpers, including singleton and staged execution. Use independent bounded worker pools, permit queues and wakeups. Admission never acquires a consensus permit. Consensus never joins an admission computation or holds a ledger lock waiting for it. Reserve at least one logical CPU for consensus on a shared validator host. On a one-CPU validator disable local proof admission while voting. Preserve the existing live-loop RPC refusal. A separate admission service may run on its own CPU. Semaphore isolation alone cannot reserve CPU time.

Start one monotonic admission deadline at RPC entry. Try the admission permit without queuing after preflight. On expiry signal cancellation, discard the result, and retain the permit until the worker stops. No timed-out job may publish a reservation. Use the same deadline for simulation. Consensus has no verification timeout. At the warning threshold emit one alert per validation pass with `height, view, proofs, units, elapsed_ms, workers, cache_hits`. On completion update `proof_latency_metrics.json` atomically, preserving `postfiat.proof_latency_metrics.v1`, `last_verify_micros` and `last_observed_unix_ms` and adding those integer fields under `pq` (`crates/node/src/lifecycle_queries.rs:99-100`, `crates/node/src/lifecycle_queries.rs:229-238`, `crates/node/src/lifecycle_queries.rs:277-296`). Serialize writers and preserve unrelated fields. A missed round or view deadline suppresses stale signing. Normal BFT timeout and view change proceed. A slow proof never produces an invalid vote.

Size `VERIFIED` at `4 × P` entries, 16 initially and 64 at maximum. Insert successful L1 statements only, keyed by `(chain_id, genesis, protocol, payment.digest())`. Under a short mutex, suppress duplicate insertions and pop the oldest insertion on overflow or shrink. Reads never promote. No proof computation under that mutex. Cache hits skip only immutable cryptography. Neither eviction order nor cancellation changes a charge.

#### B.2.1 Read-only reports

Add `postfiat-node pq-operator-policy --data-dir PATH` and `postfiat-node pq-fee-resource-policy --data-dir PATH`. The first accepts the four flags above. Each emits one JSON object followed by LF, exits 0 on success and reads a single finalized snapshot. Required common fields are `schema`, `chain_id` and `genesis_hash` strings, `protocol`, `finalized_height`, `candidate_height`, `max_pq_proofs_per_block`, `max_pq_proof_bytes_per_block`, `max_pq_verify_units_per_block` unsigned integers and `quota_active`, `pricing_active` booleans. Candidate height is finalized height plus one. Show launch defaults with inactive flags before activation.

| Schema | Additional required fields |
| --- | --- |
| `postfiat-pq-operator-policy-v1` | Unsigned `available_parallelism`, `consensus_max_verifiers`, `admission_max_verifiers`, `admission_verifier_timeout_ms`, `consensus_watchdog_warn_ms`, `cache_entries_limit`, `max_pending_bytes`, `max_pending_bytes_per_peer`, `queue_lifetime_blocks` and boolean `admission_enabled`. Report effective limits. |
| `postfiat-pq-fee-resource-policy-v1` | Unsigned `internal_units`, `shield_units`, `exit_units`, `account_limit`, `frame_limit_bytes`, `batch_limit_bytes`, `epoch_blocks`, `grace_blocks`, `reserved_exit_proofs` and the quote fields in B.3.3. |

### B.3 Admission, packing, pricing and activation

#### B.3.1 Admission before ledger mutation

Apply this local policy to submission and untrusted simulation. Simulation never reserves space. Use a pinned read-only finalized snapshot and private staged copies. No step takes a ledger write lock. Keep admission journal transactions short.

1. Enforce the existing service role and child limits. Limit a peer (socket source IP, IPv4-mapped addresses normalized, port ignored) to four proof requests and the service to 16 in the sliding interval `(now − 1 s, now]`. Count accepted attempts before decoding, including later failures. Preserve stricter existing RPC limits. At 45.31 ms each, 16 consume 724.96 ms of reference portable work per second. Reject request or action JSON over 1,048,576 bytes before decoding.
2. Check authenticated scope, chain, genesis, protocol, pool, intent and action hash. Require canonical compact action JSON. Parse PFSH03 and derive `pq_reservation`. A matching non-abandoned statement for the same authorized domain returns its stored receipt without extending lifetime. Reject a foreign owner or conflicting pending serial, output or `(payer, sequence)`. Never replace a conflicting spend by bid.
3. At `h = tip + 1` preflight the singleton meter, active fee quote, anchor, serials, commitments, account sequence, reserve, recipient and asset rules. Check projected queue capacity without evicting. Verify under the admission permit and simulate the atomic singleton. Refuse any failed receipt.
4. Recheck tip hash, height, reservations, capacity and deadline under the queue transaction. Commit all evictions, indexes and the new `Queued` record together or none. Preserve the original peer bucket across retries and restart. A changed tip requires fresh preflight.

Charge `action_json.len() + singleton_batch_json.len()` UTF-8 bytes per pending record, retaining singleton lengths after packing. Count `Queued`, `Dispatched` and `Unknown`. Bound global pending bytes at 8,388,608 and `MAX_PENDING_BYTES_PER_PEER` at 1,048,576, one eighth of the queue. This prevents a single source IP from consuming the global allowance and leaves seven peer-sized shares for other sources. A maximum Shield uses `208,514 + 208,652 = 417,166` bytes, fitting two per peer and 20 globally. Store a packed batch once by ID. Do not duplicate it per intent.

Define the bid as the rational `effective_fee / pq_verify_units`. Normalize `effective_fee = paid / F_base` in units of the uncongested resource fee. For PFT subtract any mandatory creation cost from paid and use `F_base = 1`. For issued spends use paid inner atoms and the unmultiplied signed fee as `F_base`. This avoids comparing PFT directly with issued atoms. For an eligible exact issued fee, `paid/F_base ≤ 16`. Compare fractions exactly by cross multiplication using checked 256-bit unsigned intermediates (two `u64` factors, a weight ≤255 and a factor ≤23 fit in 141 bits). These local comparisons never enter the consensus meter. Break ties by lower `received_height` then lexicographically smaller lowercase `intent_id`.

Evaluate the projected bid against the candidate height's base. Reconcile finalized inclusions first. Exclude expired or stale queued records from bidding. Stage their release in the journal, preserving ambiguous reservations until reconciliation. Only on overflow, simulate removal in reverse priority, first from the over-limit peer, then globally. Only queued PQ records are eligible. For each victim require `20 × new_bid ≥ 23 × victim_bid`, exactly 1.15×. The 15% increment discourages repeated journal writes for marginal bid improvements while allowing replacement within one 25% upward fee step. If any necessary removal fails, retain every record. Never evict `Dispatched` or `Unknown`. Expire after 64 candidate heights, so a record received at `h_recv` is valid for `h_recv + 1 … h_recv + 64`. Check finalized inclusion before release. An interrupted dispatch becomes `Unknown` and is never automatically resent. Recheck inclusion at finalized height at least `h_recv + 64` before releasing an unresolved reservation. Mark evicted, stale and expired intents `Abandoned` with no fee or chain outcome, following `crates/node/src/private_action_admission.rs:1390-1417`. Expiry cannot revoke a proof.

#### B.3.2 Deterministic multi-action packing

1. Reconcile inclusions and expiries. Pin parent, height, mandatory effects and quota. Snapshot eligible queued PQ intents in descending bid order with B.3.1 ties. Recompute fees and conflicts against that snapshot. Keep unrelated shielded queues separate. If an Exit takes the first slot, the descending order applies to the remaining slots.
2. For `P ≥ 2` try Exits in priority order until one passes the checks below. Reserve that first slot before considering any other action. Then scan the remaining records once in priority order. Skip records already tried. For `P = 1` use the ordinary order. The reservation is a proposer obligation when an Exit fits. A local producer byte setting cannot override this obligation for an Exit that fits the protocol limits. Raise the local setting to accommodate the singleton or abstain from proposing PQ. Validators cannot infer another node's queue. It gives no censorship or deadline guarantee against a malicious proposer.
3. For each tentative append skip repeated serials, commitments and payer sequences. Recompute the whole candidate ID, archive charges (the first separator changes at two), count, units, account work, `B_batch`, `L_effects` and `L_reserve`. Enforce the count, archive, unit, batch, frame and account limits and the local producer byte limit, subject to the Exit rule above. On a capacity miss keep the record queued and continue.
4. Simulate `execute_ordered_shielded_block` for the proposed prefix against a fresh clone of the **same** parent with effects applied once. Reuse verified statements. Require all receipts accepted. If the new action fails in isolation at this tip, drop it from the candidate and release it with a terminal local reason. If it only conflicts with the prefix, leave it queued. For singleton failure caused solely by this block's mandatory effects or available capacity, defer the record to the next pass. Roll back tentative keys on every skip. On local failure or changed tip discard the candidate without rejecting its members.
5. Stop at `P` or exhaustion. Do not dispatch an empty batch. Repeat the complete validation once for the final batch. Atomically journal `(batch_id, ordered intent_ids, action hashes, payload indices)` and transition all members to `Dispatched` before sending. On definite non-delivery requeue all unexpired members. On uncertainty mark the group `Unknown`. Map finalized payload receipts by position and digest, excluding effect receipts. Store each intent's own receipt, replacing the singleton assumption in `crates/node/src/private_action_admission.rs:133-161`. Replay the journal after a crash before selecting fresh work.

#### B.3.3 Epoch-latched congestion pricing

The inner fee enters the raw transaction context and the L1 statement (`tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:86-109`, `crates/types/src/pq_payment.rs:93-120`). Changing it requires a new proof. A per-block EIP-1559 tick can invalidate a 2.711 s proof at the next nominal 3 s block or change the quote eight times during a 24.618 s proof. Use finalized epochs of `PQ_FEE_EPOCH_BLOCKS = 32`, nominally 96 s. `PQ_FEE_GRACE_BLOCKS = 8` covers the first 24 nominal seconds of the next epoch. This is slightly shorter than the one-core median. Wallets crossing that boundary SHOULD provision the next step or wait for the latch.

Before `H_price_act` use A.2 fees unchanged. Epoch `j` starts at `H_price_act + 32 × j` for integer `j ≥ 0`. At the start of `H_price_act` set `epoch_start = H_price_act`, both multipliers (`previous`, `current`) to 10,000 bps and `S_used = T_target = 0`. Thereafter read the authenticated parent counters.

**Every accepted height from `H_price_act` contributes exactly once, before rollover.** Add the actual accepted meter's `pq_verify_units` to `S_used`, including every permitted `Mode::Exit` during an ordinary pause after pool activation (`h ≥ H_pq_act`, no effective Exit freeze, A.2). Add zero **only** if no PQ payment is accepted, whether paused or unpaused. Always add `floor(U_cap / 2)` to `T_target` using the quota effective at `h` after due updates. Pause, freeze, empty payloads and non-PQ blocks never suspend the denominator or the epoch clock. A rejected candidate advances neither counter.

| Accepted block | Increment to `S_used` | Increment to `T_target` |
| --- | ---: | ---: |
| Unpaused, with PQ | `250 × k + 5 × k_shield` | `floor(U_cap / 2)` |
| Ordinary pause, with eligible Exits only | `250 × k` | `floor(U_cap / 2)` |
| Any status, no accepted PQ | 0 | `floor(U_cap / 2)` |

The half-cap target leaves room for bursts and counts idle heights so sparse demand cannot look like sustained saturation. Round down at each height, including across mid-epoch changes. At `floor(U_cap / 2) ≥ 255 × P` even full blocks cannot drive an increase under a constant schedule. At launch `T_target = 32 × 512 = 16,384` per epoch. Maximum epoch usage is `32 × 4,080 = 130,560`.

```text
S_used += accepted_meter.pq_verify_units
T_target += floor(U_cap / 2)
if h - epoch_start == 31:
    previous = current
    if S_used > T_target: current = min(160000, floor(5 * previous / 4))
    if S_used < T_target: current = max(10000, ceil(4 * previous / 5))
    if S_used == T_target: current = previous
    S_used = T_target = 0
    epoch_start += 32
```

Use checked `u64` and quotient plus a nonzero-remainder bit for ceiling division. The upward step is at most 25%, the inverse downward step at most 20%. The bounds 10,000 and 160,000 bps correspond to 1× and 16× the base fee. A full launch epoch has `S_used = 32,640` for 32 four-Shield blocks and raises 10,000 to 12,500. An empty following epoch returns to 10,000. No partial window, local clock, unfinalized proposal or failed receipt contributes. Stage the update in the candidate post-state and publish only at finality.

**Post-state commitment.** Proposal, commit and replay MUST stage the same transition, including the last block's increments before testing the totals. Commit only once at finality. From `H_price_act` decode the existing post-state hash to its raw 48 bytes `R_inner` (`crates/node/src/state_commitment.rs:33-88`, `crates/node/src/state_commitment.rs:90-100`, `crates/node/src/state_commitment.rs:175-194`). Exclude the new counters from that inner hash. Compute the following root using byte concatenation and unsigned eight-byte little-endian fields in the order shown (`crates/crypto_provider/src/lib.rs:246-255`).

```text
R_pq = hash_hex("postfiat.pq_quota.state.v1",
                R_inner || LE64(H_price_act) || LE64(epoch_start) ||
                LE64(previous) || LE64(current) || LE64(S_used) || LE64(T_target))
```

The fields describe the next candidate after any rollover. Never wrap the pre-state of `H_price_act`. Persist the tuple atomically with the block and authenticate it in checkpoints. On restore, recompute and verify `R_pq` at the checkpoint height and resume at its child without adding the checkpoint block again. If counters are unavailable, rebuild from the authenticated pre-activation state through every height starting at `H_price_act`. Certificate replay follows the same rule.

During upward grace (`current > previous` and `0 ≤ h − epoch_start < 8`), use `m_bps = previous` for the minimum. Otherwise use `m_bps = current`. Cap each applicable Exit multiplier at 20,000 bps. For base fee `F_base` compute `ceil(F_base × m_bps / 10,000)` by splitting `F_base` into quotient and remainder modulo 10,000 before multiplication. Round up the scaled remainder. Check the quotient against `floor((u64::MAX − rounded_remainder) / m_bps)` before multiplying and saturate at `u64::MAX` if exceeded. Never wrap or use floating point.

| Payment | Rule at and after `H_price_act` |
| --- | --- |
| Native, all modes | Inner fee at least the scaled PFT minimum. Add the existing 10-atom creation charge only for a new native Exit destination, after scaling. At 16×, Internal costs at least 16 and Exit costs 2 or 12. Reserve rules still apply. |
| Issued Shield | Public PFT fee at least the scaled PFT minimum. Inner fee stays zero. |
| Issued Internal or Exit | Require an active exact source-series fee `F_base` from `pq_issued_fee_for_mode`. Charge the scaled amount to the existing collector. During upward grace accept either the previous or current scaled exact amount, applying the Exit cap to each. Reject other amounts. A downward step immediately uses the new exact amount. |

The Exit resource fee never exceeds `2 × F_base`. For a new native account, `2 + 10 ≤ 2 × (1 + 10)`. The cap does not waive the freeze, minimum viable note, recipient or reserve checks. An issued base change has no multiplier grace of its own. A signed issued fee of three at 12,500 bps costs four atoms, with three also valid during the upward grace. Preserve burn, collector and backing invariants in `crates/node/src/pq_payment_actions.rs:377-405` and `crates/node/src/pq_payment_actions.rs:425-452`.

Extend finalized `private_pool_snapshot` and the fee report with `pq_fee_multiplier_bps` (current), `previous_multiplier_bps`, `next_fee_epoch_height`, `grace_blocks_remaining` and `effective_min_pft_fee`, `effective_issued_fee`. Heights and multipliers are unsigned JSON integers when present. Before `H_price_act` both multipliers are 10,000. Return `grace_blocks_remaining = 8 − (h − epoch_start)` in upward grace, zero otherwise. Use null for an unscheduled issued series. Next epoch is `H_price_act` before scheduled activation, null when unscheduled, otherwise `epoch_start + 32`. The fee fields are objects keyed by `internal`, `shield` and `exit` with decimal atom strings or null when unavailable. PFT reports the resource minimum excluding creation. Issued Shield uses PFT only. Also return `issued_series_id` (string or null), `creation_fee` (decimal string) and `accepted_issued_fees` (same keys, sorted unique arrays in numeric order). Quote for finalized height plus one using the minimum eligible amount. Preserve the existing `pq_issued_fee` tuple as the effective issued Exit quote.

#### B.3.4 Signed governance and historical execution

Set `PQ_QUOTA_ACTIVATION_LEAD_BLOCKS = 64`. The lead equals one entire queue lifetime and two fee epochs. Require checked `H_incl + 64`. Use the existing `GovernanceAmendment.value: u32` and activation record's `activated_height: u64` (`crates/types/src/shielded_bridge_governance.rs:2558-2580`, `crates/types/src/shielded_bridge_governance.rs:2666-2680`). For all four kinds require `paused = false`, `activation_height = veto_until_height = 0`. A future lifecycle activation would reject the amendment at inclusion (`crates/node/src/execution_actions.rs:3885-3894`). The record dates ratification. Derive enforcement separately.

| Exact kind | Signed value | First effective height and constraints |
| --- | --- | --- |
| `pq_quota_v1_activation_height` | `H_quota_act` in `[H_incl + 64, 4,294,967,295]` | Once at `H_quota_act`. Existing atomic activation must be scheduled by that height (`crates/types/src/shielded_bridge_governance.rs:2327-2336`). Start at `(P, U_cap) = (4, 1024)`. |
| `pq_max_proofs_per_block_v1` | `P` in `[1,16]` | `H_incl + 64`, inclusion only at `H_incl ≥ H_quota_act`. Apply the step rule below. |
| `pq_max_verify_units_per_block_v1` | `U_cap` in `[256,4096]` | `H_incl + 64`, inclusion only at `H_incl ≥ H_quota_act`. |
| `pq_congestion_pricing_v1_activation_height` | `H_price_act` in `[max(H_quota_act, H_incl + 64), 4,294,967,295]` | Once at `H_price_act`. The quota start must already be recorded or ratified together. |

Extend the domain-gated allowlist and value checks in `crates/consensus_cobalt/src/internal_validation.rs:1501-1514` and `crates/consensus_cobalt/src/internal_validation.rs:1949-1999`. Reapply the same structural checks and all contextual checks in `crates/node/src/execution_actions.rs:3519-3538` and `crates/node/src/execution_actions.rs:3578-3585`, admission, signature verification, commit and replay. Restrict to A.2 domains. Require `governance_bft_quorum_v1_active` at `H_incl`, the exact active registry, declared quorum at least `floor(2n/3)+1` and at least the declared number of distinct valid active supporters and authorizations bound to the amendment. This gives 17 of 25 and 24 of 35 (`crates/types/src/core_chain.rs:502-509`, `crates/ordering_fast/src/lib.rs:343-350`). Preserve any stronger existing authority requirement. No unsigned dry run can ratify.

Validate `G_gov` as one transition, independent of input order. Reject duplicate kinds, repeated activation, empty future ranges and a second pending parameter change while the previous pair has yet to take effect at `H_incl`. Allow both parameters together. Inherit an omitted parameter from the effective pair at `H_incl`. Reject an unchanged submitted parameter or a projected pair with `U_cap < 255 × P`. Effective heights strictly increase per parameter. Raising `P` to 16 requires `U_cap ≥ 4,080` in force or paired. Lowering `U_cap` to 256 requires `P = 1`. Reject the whole subset on any failure.

**Step rule.** For an increase ending above four, consensus permits only `(P_old, P_new) = (4, 8)` or `(8, 16)`. Reject any other such increase with `pq_governance_order`. Decreases within bounds and increases up to four remain possible. Before signing **any** increase, governance participants MUST obtain passing B.5.3 results for the proposed count and deployment. Each step requires a separate ratification after the preceding count is effective. Replay enforces the signed transition and lead using chain data alone. Benchmark timings never enter block validation.

A later registry change can consume the remaining frame allowance. If no PQ payment fits with mandatory effects under B.1.3, other block kinds continue under their own rules.

Append ratified amendments and lifecycle records in the existing order (`crates/types/src/shielded_bridge_governance.rs:1691-1705`, `crates/node/src/execution_actions.rs:3999-4035`, `crates/node/src/execution_actions.rs:4541-4568`). Record the last ratified value per kind, zero before the first. Resolve effective parameters by matching amendment IDs to authenticated inclusion records and taking the last due value per kind. Missing or inconsistent history requires resync. Never infer `H_incl` from wall time or the latest tip. Existing rehearsal enablement, issue eligibility, pause, freeze and withdrawal rules remain independent. Quota ratification grants no settlement authority.

With `H_quota_act` absent or `h < H_quota_act`, run the original `PQ_REHEARSAL_PROOFS` and `PQ_REHEARSAL_BYTES` logic byte-for-byte, including prior fee-dependent atomicity, zero PQ account charge, accepted and rejected receipts, hash preimages and replay exceptions. No new field enters historical serialization. Original public-payer issued archives still need their original decoder (`docs/specs/pq-private-payments-integration.md:3`). At `h = H_quota_act` enforce B.1 even without a priced schedule. At `h = H_price_act` begin B.3.3. Never apply the current configuration retroactively. Rebuild counters from the authenticated parent on restart or branch replacement.

#### B.3.5 Failure contract

Use the first failing stage, then wire order within a stage. Governance checks domain, authority, lifecycle, range, lead, order and coupling in that order. `Layer-C` denotes deterministic block failure, `Layer-G` governance refusal and `Layer-A` local admission or delivery failure. The HTTP column applies when exposed by RPC. Set `error.code` to the exact string and `error.retryable` true only for “yes” (unchanged bytes may be tried again after the condition clears). Consensus itself returns no HTTP response. Preserve underlying execution codes as `cause` for state refusals. A worker fault cannot masquerade as a bad proof.

**L1 verifier mapping.** Parse every payment in wire order before starting parallel verification. The following mapping applies to `l1_public_statement` and `verify_l1_abortable` at `crates/privacy_binius/src/lib.rs:48-99`, including the singleton `verify_l1` path.

| Rust result | Condition | Required block result |
| --- | --- | --- |
| `VerifyError::Encoding` | `PqPayment::parts` or the L1 inner parser fails, including inconsistent encoded public flows | `pq_encoding` at structural precheck |
| `VerifyError::InvalidPublicFlow` | Shield address does not match the authorizing key or the outer signature fails | `pq_invalid_proof` |
| `VerifyError::InvalidProof` | Definite spend authorization or Binius proof failure | `pq_invalid_proof` |
| `VerifyError::InvalidProof` from cooperative abort | A worker observed cancellation | No independent verdict. Preserve the definite sibling failure if present. Otherwise return `pq_local_unavailable` without voting, or `pq_admission_timeout` for a local admission deadline. |

The caller MUST record the cause before signalling cancellation. A cancelled worker cannot establish invalidity. The standalone fixture verifier is outside this mapping.

| Code | Layer | HTTP | Retry | Trigger |
| --- | --- | ---: | --- | --- |
| `pq_encoding` | `Layer-C` | 400 | no | Invalid length, magic, mode, profile, public structure or canonical body |
| `pq_multiple_batches` | `Layer-C` | 422 | no | PQ present and ordered batch count differs from one |
| `pq_atomic_batch_required` | `Layer-C` | 422 | no | PQ batch lacks atomicity |
| `pq_mixed_batch` | `Layer-C` | 422 | no | Any other action alongside PQ |
| `pq_block_limit` | `Layer-C` | 422 | no | Binary count zero or PQ count above `P` |
| `pq_batch_id` | `Layer-C` | 422 | no | Recomputed ID, digest or payload hash mismatch |
| `pq_settlement_inactive` | `Layer-C` | 409 | yes | Domain, atomic activation, prior activation or ordinary mode gate fails |
| `pq_exit_frozen` | `Layer-C` | 409 | yes | Exit falls inside the effective freeze |
| `pq_recipient_policy` | `Layer-C` | 422 | no | Prohibited destination or recipient memo rule fails |
| `pq_archive_limit` | `Layer-C` | 413 | no | Individual archive charge exceeds 160,000 |
| `pq_block_byte_limit` | `Layer-C` | 413 | no | Sum of charges exceeds `D_cap` |
| `pq_block_unit_limit` | `Layer-C` | 422 | no | Sum of PQ units exceeds `U_cap` |
| `pq_meter_overflow` | `Layer-C` | 422 | no | Checked meter conversion or arithmetic fails |
| `pq_issue_disabled` | `Layer-C` | 422 | no | Unsupported series or inactive issued route |
| `pq_fee_unconfigured` | `Layer-C` | 409 | yes | No applicable issued fee |
| `pq_fee_mismatch` | `Layer-C` | 422 | no | Issued inner amount outside accepted exact set |
| `pq_minimum_fee` | `Layer-C` | 422 | no | PFT amount below the scaled minimum plus any creation charge |
| `pq_transport_budget` | `Layer-C` | 413 | no | Binary batch exceeds 3,000,000 or `L_frame` exceeds 4,194,304 |
| `pq_account_budget` | `Layer-C` | 422 | no | Combined checked account work exceeds genesis limit |
| `pq_state_rejected` | `Layer-C` | 422 | no | Other pool, effect, account, backing or ordered execution failure, or any failed atomic receipt |
| `pq_invalid_proof` | `Layer-C` | 422 | no | Definite L1 verification failure after structural checks, including deposit or spend signature |
| `pq_pricing_root` | `Layer-C` | 422 | no | Candidate pricing commitment disagrees with complete recomputation |
| `rpc_validator_loop_active` | `Layer-A` | 503 | yes | Existing live-loop submission exclusion |
| `private_action_rate_limited` | `Layer-A` | 429 | yes | Peer or total attempt cap reached |
| `private_action_busy` | `Layer-A` | 503 | yes | RPC child capacity unavailable |
| `pq_request_limit` | `Layer-A` | 413 | no | Request, action or imported JSON exceeds its byte or local count cap |
| `private_action_request_invalid` | `Layer-A` | 400 | no | Malformed RPC parameters or noncanonical action JSON |
| `private_action_wrong_domain` | `Layer-A` | 403 | no | Unauthorized scope or wrong chain, genesis, protocol or pool |
| `private_intent_mismatch` | `Layer-A` | 400 | no | Recomputed intent differs |
| `private_action_hash_mismatch` | `Layer-A` | 400 | no | Recomputed action hash differs |
| `private_intent_conflict` | `Layer-A` | 409 | no | Another scope owns the statement |
| `private_action_duplicate` | `Layer-A` | 409 | no | Pending conflict or already included action without matching receipt |
| `private_action_queue_full` | `Layer-A` | 429 | yes | Either byte cap remains exceeded or replacement threshold fails |
| `pq_admission_verifier_busy` | `Layer-A` | 503 | yes | No admission permit or reserved CPU available |
| `pq_admission_timeout` | `Layer-A` | 504 | yes | Admission deadline reached |
| `private_action_stale_tip` | `Layer-A` | 409 | yes | Snapshot changes before publication |
| `pq_queue_expired` | `Layer-A` | 410 | no | Lifetime ended without observed inclusion |
| `pq_queue_evicted` | `Layer-A` | 409 | no | Queued victim displaced by qualifying bid |
| `pq_transport_invalid` | `Layer-A` | 400 | no | Noncanonical frame, bad lengths, extra bytes, invalid chunk order or digest |
| `pq_local_unavailable` | `Layer-A` | 503 | yes | Incomplete local history, missing evidence, worker or storage failure |
| `pq_governance_domain` | `Layer-G` | 403 | no | New kind outside the pinned domain |
| `pq_governance_quorum` | `Layer-G` | 403 | no | BFT gate inactive, wrong registry or insufficient authenticated support |
| `pq_governance_lifecycle` | `Layer-G` | 422 | no | Nonzero lifecycle field or paused amendment |
| `pq_governance_range` | `Layer-G` | 422 | no | Zero activation value or parameter outside its hard range |
| `pq_governance_lead` | `Layer-G` | 422 | no | Height arithmetic overflow or lead under 64 |
| `pq_governance_order` | `Layer-G` | 409 | no | Missing prerequisite, repeated or pending change, no-op, skipped or disallowed increase, duplicate or reversed height |
| `pq_governance_coupling` | `Layer-G` | 422 | no | Projected `U_cap < 255 × P` |

An exact authorized retry returns the stored receipt with HTTP 200. New reservations return 202. Receipt queries for expired or evicted records return 200 with the recorded terminal code. The table governs v1 rejections. Existing non-PQ authorization, decoding and execution errors outside these stages retain their contracts.

### B.4 Worst-case resources and adversarial load

#### B.4.1 Certificate allowance

The historical 35-validator run stored 738,617 bytes for a one-transfer block. The quorum was 24. The validator-size study models three vote sets at about 30,139 bytes per retained validator plus 15,846 fixed bytes, giving `15,846 + 35 × 30,139 = 1,070,711` bytes with all 35 retained. It also records 1,713,362 bytes of FastPay effects on a different block. The 3 MB legacy batch model first fails at 38 validators for ML-DSA-65 and 28 for ML-DSA-87 (`docs/specs/validator-set-size-v1.md:27-38`, `docs/specs/validator-set-size-v1.md:90`, `docs/specs/validator-set-size-v1.md:93-94`, `docs/specs/validator-set-size-v1.md:121-130`). Those are historical formats and projections.

Allow for hex expansion of **both** a key and signature in each of three votes. The modeled increment is `3 × 2 × ((2,592 − 1,952) + (4,627 − 3,309)) = 11,748` bytes. Round `30,139 + 11,748 = 41,887` up to 42,000 and reserve 65,536 for the fixed fields, header and overhead (over four times 15,846). At `n = 35`, `L_reserve` is 1,535,536. These allocations bound inline delivery by enforcement. They cannot predict the length of every timeout certificate.

The revision also has compact votes. Three raw full sets cost `3 × (54 + n × (5 + signature_bytes))`. At 25 this gives 248,712 / 347,562 bytes for ML-DSA-65 / ML-DSA-87. At 35 it gives 348,132 / 486,522. These exclude Base64, shared fields and envelopes. A profile may reference precommit instead of duplicating signatures (`crates/types/src/compact_vote.rs:15-32`, `crates/types/src/compact_vote.rs:80-84`, `crates/node/src/consensus_artifacts_compact.rs:8-58`). Always measure the actual frame. No vote scheme change is authorized by this specification.

#### B.4.2 Six resource cases

The two tables share row IDs. Structural byte maxima are exact for the stated encodings. Time columns are **planning estimates**, conditional on the following workload. The one-core columns use `40.25 × k` and `45.31 × k` for `k` PQ payments. The four-core column uses `45.31 × ceil(k/4)`, ideal portable waves with serial non-PQ work unchanged. It excludes scheduling and serial append overhead beyond one action per wave. For qualification use the one-core projection and then measure. Round share uses the portable column before the safety factor.

For the mixed stress model allocate `3 × (8/2) × 80 = 960` ms by linear extrapolation from the two-action Orchard measurement in B.1.2. Charge 0.5 reference ms per external account unit and per vote check in one pass, a proposed allowance derived from the five signature units in B.1.1. Row 5 includes 4,096 external units. Row 6 includes 4,084 external units and `3 × 35 = 105` vote checks. These are independent stress ceilings. A particular effect set need not saturate both work and bytes. RSS entries marked “gate” are proposed peak limits for a fresh simulation process. Round 16,532 and 18,196 KiB up to the next power of two, 32,768 KiB. Allow four times that for 16 proofs or a full combined run. Full-validator RSS, repeat certificate checks and network time require a run.

| ID and workload | PQ units / account total | 1 core accelerated ms | 1 core portable ms | 4 cores ms | Round % | Peak simulation RSS KiB |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| 1. One Internal or Exit | 250 / 2 | 40.25 | 45.31 | 45.31 | 0.30 | 32,768 gate |
| 2. One Shield | 255 / 3 | 40.25 | 45.31 | 45.31 | 0.30 | 16,532 one-action reference, 32,768 gate |
| 3. Launch, four Shields | 1,020 / 12 | 161.00 | 181.24 | 45.31 | 1.21 | 18,196 mixed-mode reference, 32,768 gate |
| 4. Ceiling, 16 Shields | 4,080 / 48 | 644.00 | 724.96 | 181.24 | 4.83 | 131,072 gate |
| 5. Counterfactual three eight-action Orchard bundles, four Shields and FastPay | 1,020 / 4,108 | 3,169.00 | 3,189.24 | 3,053.31 | 21.26 | Unmeasured, excluded before verification |
| 6. Four Shields, FastPay and 35-validator certificates | 1,020 / 4,096 | 2,255.50 | 2,275.74 | 2,139.81 | 15.17 | 131,072 gate including effects |

For each `n`, `L_frame = B_batch + L_effects + 65,536 + 42,000 × n`. Broadcast counts `(n − 1) × L_frame` bytes of proposer egress for **one** full reserved inline certified send to each peer. It excludes vote gossip, retries, detached overflow and link overhead. Frame percentages use `100 × L_frame / 4,194,304`. Disk is the PQ archive charge at maximum body lengths followed by the allocation for `k` slots. It excludes block metadata, database amplification and effects. JSON means the expanded compact batch before outer escaping. Use `L_effects = 1,713,362` in rows 5 and 6, zero elsewhere.

| ID | Charged disk / allocated bytes | JSON bytes | Binary bytes | Frame at 25 / 35 bytes | Broadcast at 25 / 35 bytes | Frame % at 25 / 35 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 151,812 / 160,000 | 201,600 | 151,082 | 1,266,618 / 1,686,618 | 30,398,832 / 57,345,012 | 30.20 / 40.21 |
| 2 | 157,101 / 160,000 | 208,652 | 156,371 | 1,271,907 / 1,691,907 | 30,525,768 / 57,524,838 | 30.32 / 40.34 |
| 3 | 628,408 / 640,000 | 834,197 | 625,460 | 1,740,996 / 2,160,996 | 41,783,904 / 73,473,864 | 41.51 / 51.52 |
| 4 | 2,513,632 / 2,560,000 | 3,336,377 | 2,501,816 | 3,617,352 / 4,037,352 | 86,816,448 / 137,269,968 | 86.24 / 96.26 |
| 5 | 628,408 / 640,000 plus Orchard | ≥5,028,509 | ≥3,771,188 | ≥6,600,086 / 7,020,086 | ≥158,402,064 / 238,682,924 | ≥157.36 / 167.37 |
| 6 | 628,408 / 640,000 | 834,197 | 625,460 | 3,454,358 / 3,874,358 | 82,904,592 / 131,728,172 | 82.36 / 92.37 |

Row 5 deliberately combines independent maxima outside the current atomic shape. It adds only `3 × 1,048,576 = 3,145,728` raw proof bytes or `3 × 1,398,104` Base64 bytes to row 3, omitting Orchard framing, ciphertexts and signatures. Even that binary subtotal exceeds the batch limit by 771,188 bytes. The combined account charge exceeds 4,096 by 12. The illustrative doubled shielded time is `2 × (960 + 181.24) = 2,282.48` ms, 782.48 ms over the shielded allocation. This is a capacity counterexample, not a reachable benchmark.

Row 6 leaves 319,946 inline bytes at 35. Its doubled portable model including the M5 48.89 ms commit maximum is `2 × (2,275.74 + 48.89) = 4,649.26` ms. That leaves 10,350.74 ms for remaining round work. The PQ component alone consumes 362.48 ms with margin. The frame and account inequalities are enforced. A 15 s end-to-end bound cannot be proved from these CPU samples. B.5 requires measuring it under both schemes.

**FastPay headroom at 35 validators.** With `L_reserve = 1,535,536`, row 3 leaves 2,033,308 bytes for effects. Even with maximum-size Shields, row 4 leaves `4,194,304 − 1,535,536 − 2,501,816 = 156,952` bytes, the worst-case headroom at `P = 16`, `n = 35`. Using the full 2,560,000 archive allocation in place of `B_batch` would leave 98,768 bytes. A generic 3,000,000-byte payload plus `L_reserve` would require 4,535,536 bytes.

Filling all 16 slots first would crowd out the historical 1,713,362-byte effect vector. B.1.3 reserves at least the actual mandatory vector size on each proposal. With that vector, only `4,194,304 − 1,535,536 − 1,713,362 = 945,406` batch bytes remain. Thus at most `floor((945,406 − 8) / 156,363) = 6` maximum-size Shields fit before the account check. A larger vector can defer PQ entirely. This protects required FastPay effects without promising PQ throughput under sustained load. Governance MUST verify both the reduced batch and non-PQ fallback before approving 16 at this roster size.

#### B.4.3 Adversarial cases

| Construction | Cost without the proposed rule | V1 response | Residual per validator |
| --- | --- | --- | --- |
| Repeat the three A.4 mutations with distinct inputs. Place the last-sibling failure last. | Cheap failures have test thresholds only. A late failure can consume all four proof checks. Singleton consensus shares the admission path. | Rate and permit checks precede untrusted proof work. Check all public inputs first. Signal cooperative abort after definite failure. | At most `P` starts per candidate, no assumed cancellation saving. Model 181.24 / 724.96 portable ms at 4 / 16. At most 16 admitted attempts per second per service. |
| Fill a fresh 3 MB batch and attach three sets of 35 ML-DSA-87 votes, effects and late evidence. | The B.4.1 reservation alone overflows the frame by 341,232 bytes. Historical L4 binds at 28. | Reject `L_frame` overflow before proofs. Measure inline bytes and detach oversized evidence. | 4,194,304 bytes per frame. At most 134,217,728 metadata bytes per peer assembly. Row 4 leaves 156,952 for effects. |
| Combine Orchard, Binius, SLH-DSA owner work and ML-DSA-87 approvals. | One Orchard plus two PQ passes the shape test at baseline. Row 5 illustrates the larger independent-cap sum. | Reject any mixing. Count all PQ authorizations alongside owner work and votes. | Zero proof starts for a mixed payload. A four-Shield batch permits at most `floor(4,084/128) = 31` root-cost checks before other effects. |
| Fill reservations with distinct outputs, repeated serials or higher bids for the same payer sequence. | A single source can target the entire 8 MiB pending allowance. Each maximum Shield consumes 417,166 bytes in the proposed compact accounting. | Conflict before crypto, commit-time recheck, peer cap, 23/20 replacement and inclusion-aware expiry. | Two maximum-size Shields per peer, 20 globally. Smaller records remain byte-bounded. Unknown delivery can retain space for the lifetime. |
| Split five payments into two batches or use non-atomic PQ under a bare schedule. | Existing iterator already counts both batches together. Non-atomic bodies can still cost four checks before rejected receipts. | Reject second batch and non-atomic shape before proof work regardless of pricing. | Zero starts for either shape. A well-formed atomic candidate failing late can cost `P` checks. |

The work limits are per candidate. Repeated views, peers and distinct proposals consume additional resources. Preserve existing proposer authentication and consensus safety checks before scheduling expensive validation.

### B.5 Rust acceptance tests and rollout

#### B.5.1 Required tests

All tests in this matrix are proposed. Prefix each name with the indicated module path. The module keys identify Cargo packages and paths within their library test binaries.

| Key | Cargo package | Rust module |
| --- | --- | --- |
| `MOD-T` | `postfiat-types` | `pq_payment::pq_quota_v1` |
| `MOD-G` | `postfiat-consensus-cobalt` | `tests::pq_quota_v1` |
| `MOD-N` | `postfiat-node` | `tests::pq_quota_v1` |
| `MOD-V` | `postfiat-privacy-binius` | `tests::pq_quota_v1` |

Register the cases as ordinary tests. The resource case runs correctness assertions without the benchmark switch and collects timings with it. Use injected clocks and barriers for deadlines, never sleeps for consensus assertions.

| Module | Test name | Fixture and required result |
| --- | --- | --- |
| `MOD-T` | `weights_and_limits` | Internal, Exit, Shield yield (250,2), (250,2), (255,3). Enumerate `P = 1…16` and all mode counts, verifying `250 × k + 5 × k_shield` and `2 × k + k_shield`. Unknown profile gives `pq_encoding`. |
| `MOD-T` | `canonical_lengths` | Assert single reference 408, storage 334, second-action separator 1, five maximum structural Shield frames 1,042,712 compact JSON bytes and 16 binary 2,501,816. Body framing at 160,000 passes and 160,001 gives `pq_archive_limit`. |
| `MOD-T` | `meter_injected_boundaries` | Inject accumulator values exactly at `D_cap` and `U_cap` then add one. Expect `pq_block_byte_limit` and `pq_block_unit_limit` respectively. Add one to `u64::MAX` for `pq_meter_overflow`. These cases bypass coupling only in the unit fixture. |
| `MOD-G` | `signed_kind_domain_and_ranges` | Exercise all four kinds on both allowed domains and a foreign genesis. Reject foreign with `pq_governance_domain`, `P` of 0 or 17 and `U_cap` of 255 or 4,097 with `pq_governance_range`. Reject paused lifecycle with `pq_governance_lifecycle`. |
| `MOD-N` | `quorum_lead_and_pair_order` | At `H_incl = 100` reject `H_quota_act = 163` with `pq_governance_lead`, accept 164. At `n = 35` reject 23 distinct signers or inactive BFT with `pq_governance_quorum`. With 24 reject a direct increase to 16 at 164 with `pq_governance_order`. Accept `(8,2048)` at 164, due 228, then `(16,4096)` at 228, due 292, in either parameter order. At 228 reject the alternative `(16,4079)` with `pq_governance_coupling`. Reject a second pending change with `pq_governance_order`. |
| `MOD-N` | `same_verdict_every_path` | Four Shields pass at launch, fifth gives `pq_block_limit`. Compare meter fields, codes and roots across proposal, prepare, precommit with and without cached target, commit, certificate replay and full replay. Mutating effects invalidates reuse. |
| `MOD-N` | `reject_split_mixed_and_nonatomic_before_crypto` | Two batches, Orchard plus PQ and bare-schedule non-atomic PQ give `pq_multiple_batches`, `pq_mixed_batch` and `pq_atomic_batch_required` respectively. Instrument all workers and assert zero starts. |
| `MOD-N` | `fastpay_and_pq_share_account_limit` | With 12 account units from four Shields, 4,084 external units pass and 4,085 give `pq_account_budget`. An override of 11 and no effects also gives `pq_account_budget`. Check owner bands and vote counts. |
| `MOD-N` | `frame_and_detachment_boundaries` | At `P = 16`, `n = 35` and `B_batch = 2,501,816`, `L_effects = 156,952` passes and `L_effects + 1` gives `pq_transport_budget`. Inject exactly 3,000,000 and 3,000,001 at the isolated batch guard for success and `pq_transport_budget`. Round-trip each B.1.3 envelope with empty and nonempty effects and detached timeout evidence. Require byte-identical authenticated payloads. Reorder, truncate or corrupt chunks for `pq_transport_invalid`. |
| `MOD-V` | `l1_faults_and_abort` | Mutate inner offsets 7,548, 74,030 and last byte, then outer Shield signature separately. Assert inner `InvalidProof`, outer `InvalidPublicFlow` and `Encoding` for malformed framing. Race a failing sibling with a valid one and preserve the valid statement on a clean retry. |
| `MOD-N` | `verifier_error_mapping` | Assert `pq_encoding` for malformed framing and `pq_invalid_proof` for either definite signature or proof failure. Reverse worker completion order and require the same code. Cancellation alone yields no block verdict. |
| `MOD-N` | `isolated_workers_and_fifo` | Hold every admission slot. Verify one and four consensus proofs. Test `P = 1` and `n_cpu = 1`. Advance the admission clock to 5,000 ms for `pq_admission_timeout`. FIFO hit never promotes. Insert 17 successes at launch and evict the first. Mutate each key field for a miss. |
| `MOD-N` | `policy_and_watchdog` | At `n_cpu = 8` and `P = 4` expect 4 and 2 permits. Reject zero and timeout 30,001. Validate both report schemas. At 1,500 ms emit one alert, at missed deadlines no vote. Final replay root unchanged. |
| `MOD-N` | `queue_threshold_conflicts_and_crash` | Fill exact peer and global caps. Reject a 114/100 replacement, accept 115/100 at equal weights. Never evict ambiguous deliveries. Race the same serial, output and payer sequence. Verify one reservation survives restart, expiry at `h_recv + 65` and inclusion-before-release. |
| `MOD-N` | `pack_exit_and_drop_stale_tail` | Queue four higher bids, one Exit and a stale debit. Assert first eligible Exit, descending remaining bids and stable ties. Skip stale candidate, retain valid prefix, match per-intent receipts with effects and recover after dispatch interruption. |
| `MOD-N` | `pack_mandatory_effects_first` | At `P = 16`, `n = 35`, isolate frame accounting with 1,713,362 effect bytes. Six maximum Shield bodies fit and seven fail. Leave fewer bytes than the smallest queued singleton and require non-PQ fallback with every obligatory effect intact. |
| `MOD-N` | `fee_epoch_vectors_and_pause` | At 12,500 bps inject `S_used` of 16,383, 16,384 and 16,385 against `T_target = 16,384`. Expect 10,000, 12,500 and 15,625 respectively. With `U_cap = 1,500`, three Internals per block for 32 blocks yield `S_used = T_target = 24,000` before reset. Check both clamps. For the paused Exit below require +250 usage and `+floor(U_cap / 2)` target on all paths. |
| `MOD-N` | `fee_grace_exit_and_collector` | `F_base = 3` at 10,000 → 12,500 accepts 3 and 4 through offset 7, only 4 at offset 8. Check `pq_fee_mismatch`, 16× native fees, new-account Exit 12, issued Exit ≤6, exact collector custody and `u64::MAX` arithmetic. |
| `MOD-N` | `archive_boundary_and_restart` | Replay offsets −1 and 0 from `H_quota_act` and offsets −1, 0, 31, 32, 39 and 40 from `H_price_act` through cold, warm and checkpoint restore paths. Assert historical byte identity, same receipts and post-state, no double increment on retries. Tamper `S_used` for `pq_pricing_root`. |
| `MOD-N` | `resource_qualification` | Under `PQ_VALIDATOR_BENCH=1` emit each B.4 row's actual bytes, per-stage timings, worker count and peak RSS for supported cases. Reject row 5 before proof work. Test both backends at one and four pinned cores. |

**`fee_epoch_vectors_and_pause` — paused Exit vector.** Use a previously activated pool with no active Exit freeze. Begin a pricing epoch under an ordinary pause and schedule a unit update due at offset 2. The odd limit changes the target by one so the test detects both stale quota lookup and incorrect rounding.

| Epoch offset | Accepted block | `U_cap` | Usage added | Target added | Post-state `(S_used, T_target)` |
| ---: | --- | ---: | ---: | ---: | ---: |
| 0 | Paused, no PQ | 1,024 | 0 | 512 | (0, 512) |
| 1 | Paused, one valid `Mode::Exit` | 1,024 | 250 | 512 | (250, 1,024) |
| 2 | Paused, no PQ | 1,027 | 0 | 513 | (250, 1,537) |
| 3 | Unpaused, no PQ | 1,027 | 0 | 513 | (250, 2,050) |

At offset 1 assert `ΔS_used = 250` and `ΔT_target = floor(U_cap / 2) = 512`, with unchanged multipliers and epoch start. At every row require byte-identical pricing counters and post-state roots across proposal, commit, authenticated checkpoint restoration and replay. Restore the parent and apply the Exit block once. Separately restore that block's own checkpoint and resume at offset 2 to rule out double charging.

#### B.5.2 Reproduction commands

Run from the repository root in a build-enabled checkout. The following tests already exist (`crates/privacy_binius/src/lib.rs:151-156`, `crates/privacy_binius/src/lib.rs:185-191`, `crates/node/src/tests/pq_payment_activation.rs:158-170`). The harness switch and benchmark call are in `crates/node/src/tests/pq_payment_accounting.rs:519-546` and `crates/node/src/tests/pq_payment_accounting.rs:835-845`. Module registration is in `crates/node/src/lib_tests.rs:55-57`. The portable feature is in `crates/privacy_binius/Cargo.toml:8-9`. Choose an idle permitted CPU for `CPU` (shown as 3, the M5 portable CPU).

```bash
set -eu
CPU=3
cargo test --release -p postfiat-privacy-binius --lib \
  tests::fail_fast_dos_rejects_bad_sig_bad_pow_and_aborts_siblings \
  -- --exact --nocapture --test-threads=1
cargo test --release -p postfiat-node --lib tests::pq_payment_activation:: \
  -- --test-threads=1
test_name=tests::pq_payment_accounting::two_wallets_settle_both_assets_and_reconcile_every_certified_block
PQ_VALIDATOR_BENCH=1 RAYON_NUM_THREADS=1 taskset -c "$CPU" \
  cargo test --release -p postfiat-node --lib "$test_name" \
  -- --exact --nocapture --test-threads=1
PQ_VALIDATOR_BENCH=1 RAYON_NUM_THREADS=1 taskset -c "$CPU" \
  cargo test --release -p postfiat-node --lib \
  --features postfiat-privacy-binius/portable "$test_name" \
  -- --exact --nocapture --test-threads=1
```

After implementation run the matrix below. The qualification test MUST take the worker count from the size of its pinned CPU set and inject that local setting. Keep Rayon at one thread per proof. Substitute four idle physical cores available on the host for 0–3. A filter matching zero tests fails the gate.

```bash
set -eu
for package in postfiat-types postfiat-consensus-cobalt postfiat-privacy-binius postfiat-node
do
  cargo test --release -p "$package" --lib pq_quota_v1:: -- --test-threads=1
done
for cpus in 3 0-3
do
  PQ_VALIDATOR_BENCH=1 RAYON_NUM_THREADS=1 taskset -c "$cpus" \
    cargo test --release -p postfiat-node --lib \
    tests::pq_quota_v1::resource_qualification -- --exact --nocapture --test-threads=1
  PQ_VALIDATOR_BENCH=1 RAYON_NUM_THREADS=1 taskset -c "$cpus" \
    cargo test --release -p postfiat-node --lib \
    --features postfiat-privacy-binius/portable \
    tests::pq_quota_v1::resource_qualification -- --exact --nocapture --test-threads=1
done
```

#### B.5.3 Release gate

- [ ] Compare a frozen archived chain through `H_quota_act − 1` against the original decoder, byte for byte for batch IDs, receipts, certificates and state roots. Include the historical failed atomic and non-atomic issued cases (`crates/node/src/tests/pq_payment_activation.rs:693-705`, `crates/node/src/tests/pq_payment_activation.rs:747-755`). Rebuild from genesis and from a checkpoint spanning two pricing epochs.
- [ ] For each proposed `P` and CPU class, run 21 warm and 21 cold samples per asset, mode, valid case and late rejection on each backend, with 1,024 unrelated pairs and a 128 MiB cold sweep. Report median, p95 and maximum, CPU model, affinity, build flags, actual archive and frame lengths, fresh-process RSS and durable commit latency. Require single-action maximum below 50 ms and twice the observed maximum full PQ pass at `P` at most 1,500 ms. Enforce B.4 RSS gates, using the next larger tabulated count for intervening `P`.
- [ ] Qualify launch at four and each increase separately. Before signing the 4 → 8 or 8 → 16 step, run the proposed count on a live test consensus network with concurrent admission, effects, voting and persistence. Use 25 and 35 validators, both ML-DSA vote profiles in compatible domains, both backends and each supported CPU class. Include four pinned cores with concurrent proof workers and a one-core control. Run admission on a separate service where B.2 requires it. Use fresh, uncached full batches, full roster votes and maximum fitting effects. Exercise B.4.2 FastPay fallback separately.
- [ ] For each configuration collect at least 1,000 consecutive ordinary full blocks under saturated admission, including the 32-block epoch test. This gives ten observations above the p99 rank at the minimum sample size. Per validator, time the full PQ pass from precheck through the last verification and ordered staging, including worker waits. Report p95 and p99 by nearest rank separately for each configuration and validator. Both MUST be ≤750 ms, preserving the 2× allowance. Retain the doubled maximum gate above. Every ordinary round MUST finish under 15,000 ms with frames ≤4,194,304 bytes, zero divergent roots and zero duplicate charges. Separately force a view change, record the timeout and verify next-view recovery, catch-up and restart. Missing or failing results block the increase. Hold the current count until the proposed step passes.
- [ ] Deploy readers, binary relay, archive import, pricing state persistence, quote consumers and policy reports to every participating node before ratification. Confirm activation and the first two epoch transitions by comparing finalized snapshots and independent replay. A failed gate blocks the proposed activation or increase. Once effective, correct capacity by a new ratified pair with the full lead. Local throttling cannot change historical validity.
