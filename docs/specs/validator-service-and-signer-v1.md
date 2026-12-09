# Validator Service and Signer Specification

**Document Scope and Structure:**
- **Target Architecture (Sections 1–5 — unbuilt on `main`):** Normative v2 architecture for `validator-service`. It defines the target consensus loop, isolated signer kernel (`SignerGuard v3`), remote hardware-backed `2f_s + 1` Raft custody, mandatory key separation, and accountable-safety forensics aligned with HotStuff (Yin et al., PODC 2019), HotStuff-2 (Malkhi & Nayak, ePrint 2023/397), Horcrux (Strangelove Ventures, 2024), BFT Protocol Forensics (Sheng et al., `arXiv:2010.06785`, ACM CCS 2021), and Ebb-and-Flow availability-finality trade-offs and buffering (Neu, Tas, & Tse, `arXiv:2009.04987`, IEEE S&P 2021). Target and baseline live in this single component spec for unified review; Phase 1 implementation splits exact wire encodings, enclave attestation, and slashing contracts into dedicated sibling specs.
- **As-Built Baseline (`On main today`, Sections 6–12):** Factual inventory of the Rust code running on `public/main` (`42cdd44e0`, 2026-12-09). Source line citations and executed test commands in Section 11 remain pinned to `3e0eeaffd` (#557). Post-`3e0eeaffd` merges (`#556`, `#565`, `#567`, `#568`, `#595`, `#596`, `#613`) were verified by source inspection on `42cdd44e0` and are marked explicitly.

**Component:** `validator-service` (`superstructure/validator-service/component.toml`).
**Code:** `crates/node` (`postfiat-node`) and `crates/ordering_fast`.
**Lean models:** `formal/lean/validator-signer-guard` and `formal/lean/consensus-v2` (on `superstructure/manifests`; Section 8 lists current proof scope and target extensions).
**Live fleet records:** Sourced from repository documents (custody last reviewed 2026-12-02; running release and height read 2026-12-03, reported 2026-12-04). No live validator host was opened.

---

## 1. Overview, Glossary, and Core Choices

### 1.1 Role of This Component

The validator service runs Post Fiat Layer 1's block loop, consensus transport, pre-sign storage verification, isolated signing boundary, and release-upgrade CLI. Six validators currently run `postfiat-wan-devnet-2` with quorum `q = 5`. A block finalizes only after collecting a non-nil `Precommit` certificate of at least `q = floor(2n/3) + 1` verified committee signatures. Production committees expand to `n = 3f + 1` — at least `n = 7` (`f = 2`), with `n >= 10` (`f >= 3`) standard and `n_max = 100` maximum under concatenated ML-DSA-87 signatures — so one planned maintenance window plus one unplanned outage does not halt finality.

### 1.2 Plain-English Glossary

- **Round:** One `(height, view)` pair. Height counts finalized blocks in order; view counts leader retries when a leader stalls at that height.
- **Quorum certificate (`QC`):** Signed proof that at least `q` active validators agreed on one block (or nil) in one voting phase (`Prepare` or `Precommit`).
- **Isolated signer watermark:** Durable state saved and synced before any signature leaves the signer. It prevents a crashed or compromised validator host from double-signing.
- **`high_qc`:** The highest-view verified `Prepare` QC a node has seen for the current height.
- **`locked_qc`:** The `Prepare` QC for a block a validator already precommitted. Once locked, the validator refuses to vote for a competing block unless shown a valid `Prepare` QC from a strictly higher view.
- **Timeout Certificate (`TC`):** At least `q` signed timeout votes authorizing the committee to move to `view + 1`, carrying the single highest `Prepare` QC reported by those voters.
- **`MergeSameBlock`:** The TC validation rule that rejects a Timeout Certificate if two included voters cite different blocks at the same highest `Prepare` QC view.
- **Bracha wake-up (`TimeoutAmplifyV1`):** Broadcasting a compact bundle of `f + 1` timeout votes (at least one honest) so lagging honest validators time out immediately in one round trip.
- **Equivocation evidence:** Two validly signed, conflicting consensus or fast-lane messages from the same validator on the same chain.
- **Accountable safety:** The property that whenever two rival blocks finalize at one height, observers can cryptographically prove at least `f + 1` validators cheated without framing any honest validator.
- **Raft signer cluster:** A private group of `2f_s + 1` remote signing hosts (`3` minimum, `5` standard) that replicate signer state via Raft and require hardware-attested quorum agreement before releasing a signature.
- **SP1 egress guests:** Zero-knowledge bridge verifier programs (`pfusdc-egress`, `pft-lane-export`, `pftl-uniswap-receipt`) that verify finalized block headers and state roots before releasing bridged funds.
- **Floor (`--min-height`):** A one-way minimum block height stored in the signer; signing below it is permanently refused.
- **Wire formats from [`block-and-vote-format-v1.md`](block-and-vote-format-v1.md):** `BV4` (compact binary certificates) and `BV7` (binary frame `PFFRM1`, proposal `PFPROP1`, vote `PFVOTE1`, timeout vote `PFTMOV1`, QC delivery `PFQC1`, QC fetch `PFQCRQ1`, and body request/reply types 9 and 10).

### 1.3 Core Architectural Choices

1. **Two-phase finality with compact TCs and rotation-coupled `Δ_vc` (Sections 2.1–2.2):**
   - *Design:* Retain two-phase finality (`Prepare`, then `Precommit`). Broadcast single-`high_qc` `TC(h, v - 1)` immediately, wait a deterministic `Δ_vc(v)` before proposing (skipped when `tc.high_qc.view == v - 1`), and double timers once per `f + 1` leader rotation.
   - *Why alternatives fail:* Proposing immediately without a sync wait admits HotStuff §4.4 livelock. Embedding all `q` prior QCs exceeds the `4 MiB` wire cap at `14 QCs`. Capping timeouts at `300 s` violates HotStuff Theorem 4, and adding a third voting phase raises steady-state latency until SP1 egress guests support pipelined headers.
2. **Full BFT safety kernel inside the isolated signer (`SignerGuard v3`, Section 3):**
   - *Design:* Enforce strict lexicographic `(height, view)` monotonicity, `Proposal < Prepare < Precommit < Timeout` phase order, cross-height parent-hash checks, unconditional `valid_qc` verification, cross-view `locked_qc` rules, certified-only height and view jumps, and idempotent timeout retries inside the signer.
   - *Why alternatives fail:* Round-only watermarks let a compromised daemon coerce cross-view forks. Uncertified jumps let a compromised daemon brick the watermark. Allowing `Precommit` after `Timeout` in one view wastes rounds (tracked as `#375`).
3. **All-`n` precommit, Byzantine-resilient dissemination, safe fallback, and isolated Queue `Q` (Sections 2.1, 2.3–2.4):**
   - *Design:* Send `prepareQC` to all `n` validators with stateless precommit. At `n >= 16`, pair `1Δ` direct compact headers with `f + 1`-seeded certificate relays and interior-disjoint payload trees. Raise the legacy 14-slot P2P concurrency cap (rule R35, Section 6.3) to `>= 2n`, route `PFTMOV1` star-style with rate-limited `TimeoutAmplifyV1`, isolate pending messages in a `24n`-slot Queue `Q`, and gate heartbeats from committed `block_clock`.
   - *Why alternatives fail:* Subset precommit lets one Byzantine validator abort every round. A single unhardened relay tree lets `<= f` interior relays blackhole a subtree. Local wall-clock heartbeat timers split honest voters under network jitter.
4. **Remote hybrid PQ-mTLS (`PFSRPC1`), stateful-majority `2f_s + 1` Raft HA, and fast-lane isolation (Sections 4.1–4.4):**
   - *Design:* Run consensus signing on `2f_s + 1` private remote hosts over `X25519MLKEM768` + pinned ML-DSA-87 mTLS with a Raft-committed active-client lease, stateful hardware anti-rollback on a single vetted vendor profile, async QC pre-warming, and a separate `Committee` signer cluster for FastPay and FastSwap.
   - *Why alternatives fail:* Local Unix sockets expose keys to host `root`. At `n = 6` (`f = 1`), an unreplicated local watermark turns one disk fault into an outage that consumes the sole fault-tolerance slot. Spreading full-key copies across multiple TEE vendors widens 1-of-N extraction risk to the weakest vendor, and classical threshold Ed25519 violates Post Fiat's post-quantum mandate (`SignerBackend` supports on-chain key rotation [rule R32, Section 6.3] and DKG migration to threshold ML-DSA-87 once standardized).
5. **Unconditional `Link` key separation and 3-custodian release split (Section 4.5):**
   - *Design:* Make the `Link` key mandatory across all builds, split the three release keys across three independent human hardware custodians, and require `ExecStartPre` `release-manifest-verify` on every service unit.
   - *Why alternatives fail:* Overloading the consensus vote key forces P2P frames across remote hardware latency boundaries. Single-custodian release keys (finding V2, Section 7.3) break the `f < n/3` assumption across the entire fleet.
6. **Self-contained Kind 1–4 accountable safety, time-based `T_unbond`, and two-regime slashing (Section 5):**
   - *Design:* Bind `Prepare` votes to `opt(valid_qc_view, H384(valid_qc_id))` unconditionally while locked, retain unlocking QCs and proofs outside height-16 pruning for `T_unbond = max(21 days, 1,000 blocks)`, cap rolling bridge egress at `<= 0.5 × (2q - n) × bond_deposit`, trigger automatic circuit-breakers on conflicting commits, enforce Regime 1 `50%` on-chain slashing, and enforce Regime 2 `100%` slashing with exoneration-by-disclosure after proven forks.
   - *Why alternatives fail:* Pruning round files after 16 blocks destroys evidence. Naive `PrecommitQC(v_1) ∩ PrecommitQC(v_2)` slashing convicts honest unlocked validators. Opaque hashes without Regime 2 disclosure let cartels evade slashing, and a 200,000-block window stretches idle unbonding to `~694 days`.

### 1.4 Rollout Sequence: Immediate Mitigations vs. Target Phases

1. **Immediate mitigations (no new Rust code required on `main` today):**
   - Split the three release keys across three independent human custodians on separate hardware tokens, closing single-custodian release-key exposure (finding V2, Section 7.3).
   - Deploy the already-built two-user isolated Unix-socket signer (`validator-signer-serve`, Section 6.3 R19–R29) on all live validators to remove plaintext key-file units (finding V1, Section 7.3) until Section 4 remote hardware HA ships.
2. **Phase 1 — New Devnet Launch Gate:**
   - Ship Section 2 (consensus and liveness) and Section 3 (`SignerGuard v3` with Lean 4 proofs).
   - Ship Section 4.1–4.4 core implementation (`3`-node `PFSRPC1` + Raft signer HA passing WAN chaos and soak tests on devnet) and Section 4.5 (mandatory `Link` key, `ExecStartPre` release checks, findings V3–V16).
   - Ship Section 5 forensic retention, Kind 1–4 detection, and circuit-breakers with economic slashing disabled.
3. **Phase 2 — Mainnet & Slashing Gate:**
   - Complete `n = 100` hardware latency benchmarks on target TPM-backed confidential VM + HSM nodes and expand production signer clusters to `5` stateful nodes (`f_s = 2`) with separate `Committee` fast-lane clusters.
   - Expand the active committee to `n >= 7` (`f >= 2`), complete external audits of the standalone enclave attestation specification and slashing contracts, and verify zero committee validators report `plaintext_key_file` custody (rule R33, Section 6.3) before enabling bonded PFTL slashing and institutional bridge caps.

### 1.5 Out of Scope and Cross-Layer Boundaries

- Pure in-memory Consensus v2 vote/commit verification primitives and canonical binary wire layouts: [`mempool-and-ordering-v1.md`](mempool-and-ordering-v1.md) and [`block-and-vote-format-v1.md`](block-and-vote-format-v1.md). Section 2 specifies the validator service's loop, pacemaker, dissemination, and the coordinated v2 wire amendments required to operate them.
- Transaction execution, state roots, and Orchard proofs: `execution` and `orchard-private-payments-v1.md`.
- FastPay and FastSwap reservation internals (`crates/node/src/validator_signer_guard/fastpay.rs`, `fastswap.rs`). **Cross-layer invariant:** main BFT consensus liveness never blocks on fast-lane `Committee` availability, and conflicting fast-lane certificates trigger deterministic lane isolation (Kind 4) without halting BFT block finalization.
- Read-replica RPC profiles, `top`, and uptime feed: [`validator-rpc-profiles-v1.md`](validator-rpc-profiles-v1.md).
- Multi-scheme cryptography and keyed state layout: [`signatures-multischeme-v1.md`](signatures-multischeme-v1.md), [`ledger-state-by-key-v1.md`](ledger-state-by-key-v1.md), and [`consensus-compact-vote-v1.md`](consensus-compact-vote-v1.md).

---

## 2. Target Consensus Loop and Liveness (`Target — Unbuilt`)

Shared-rule changes activate at genesis height 1 on the new devnet, or at a governance-ratified activation height paired with Section 4.4 cutover migration.

### 2.1 Compact Timeout Certificates and Dissemination

1. **Compact `PFTMOV1` timeout votes:**
   - *Wire fields:* Each `PFTMOV1` vote carries `(domain, height, view, opt(high_qc_view, high_qc_block_id), validator_id, scheme_tag)` rather than `~315 KB` of `PrepareQC` bytes. It uses `msg_type = 3` and signing context `postfiat-l1-v2/consensus-timeout-vote/v3`, mapping to `ConsensusPhase::Timeout`.
   - *QC delivery:* During star view-change, voters citing a non-nil `high_qc` push that `PrepareQC` once to `leader(h, v + 1)` via `PFQC1`. During fallback, peers send compact `PFTMOV1` only and fetch the single highest `PrepareQC` on demand via `PFQCRQ1` from its signers' echo registers.
   - *Byzantine citation exclusion:* Aggregators retry `PFQCRQ1` across multiple signers within `Δ_tc_wait(v)` before excluding an unresolvable citation. Because at least `q` honest voters cite only available `PrepareQC`s, an honest aggregator forms a valid TC without relying on Byzantine peers.
2. **Single-`high_qc` `CanonicalTimeoutCertificateV1` (amendment to `BV4`):**
   - Aggregators trim every `CanonicalQuorumCertificateV1` and `CanonicalTimeoutCertificateV1` `CompactVoteSet` to **exactly `q` distinct verified votes**.
   - Each TC carries those `q` verified `PFTMOV1` votes, their `q` signed `(high_qc_view, high_qc_block_id)` tuples, and at most one embedded `Prepare` QC (`tc.high_qc`) for `height` with `view <= tc.view`.
   - Let `v_max` be the highest `high_qc_view` among the included votes. When `v_max` exists, `tc.high_qc` MUST be `Some(qc)` with `qc.view >= v_max`, matching the unique block at `v_max` under `MergeSameBlock`.
3. **Committee cap (`n_max = 100`) and P2P concurrency scaling:**
   - Under concatenated ML-DSA-87 (`4,627 B` signatures), governance caps committee size at `n_max = 100` (`q = 67`) until PQ threshold or aggregate signatures replace signature lists.
   - Trimming certificates to `q = 67` votes bounds every `PrepareQC` to `<= 315 KB`, every `TC` to `<= 630 KB`, and a worst-case `PFSRPC1` signer call (`PrecommitQC(h - 1) + TC(h, v - 1) + valid_qc`) to `~1.20 MiB` (`4 × 67 × 4,627 B = 1,240,036 B` plus framing). The `2 MiB` `PFSRPC1` limit would not breach until `n >= 170` (`q = 114`).
   - *P2P concurrency (amends R34/R35):* Target validators raise R35's 14-slot topology ceiling to `>= 2n` concurrent topology request slots (`>= 200` at `n_max = 100`), split into separate priority pools for compact control headers/votes versus bulk payload/QC pulls.
4. **Byzantine-resilient dissemination:**
   - `leader(h, v)` sends full `TC(h, v - 1)` once at the start of `Δ_vc(v)`. `PFPROP1` carries only the 48-byte `tc_id = H384(TC(h, v - 1))`, `CanonicalProposalV1`, and optional `proposal.valid_qc` (`<= 330 KB` at `n = 100`).
   - *Small committees (`n < 16`):* Leaders unicast all certificates and payloads directly to all `n - 1` active peers (`<= 1Δ` delivery).
   - *Control plane (`16 <= n <= 100`, `1Δ` direct unicast):* `leader(h, v)` directly unicasts a `~256 B` header (`height, view, msg_type, cert_id, block_id`) for every `TC`, `PFPROP1`, `PrepareQC`, `PrecommitQC`, and `TimeoutAmplifyV1` to all `n - 1` peers (`25.3 KB` total egress at `n = 100`). Every honest peer learns of a new certificate within `1Δ`.
   - *Certificate relay (`f + 1` seeds, `2Δ` nominal / `4Δ` adversarial):* Select `f + 1` deterministic level-1 seed relays at indices `(leader_idx + 1 + i) mod n` for `i = 0..f` in `sorted_committee` (`34` seeds at `n = 100`, so at least one honest seed holds the bytes by `1Δ`). Partition the remaining `n - 1 - (f + 1)` leaves evenly across `f + 1` slices (`<= 2` leaves per slice at `n = 100`). Each seed forwards to its own `<= 2` leaves plus `2` backup leaves in slice `(i + 1) mod (f + 1)`, giving every leaf two disjoint level-1 seeds. If a peer receives the `1Δ` header without bytes after `pull_grace_cert(v) = Δ_net_est × 2^rotation_epoch(v)`, it pulls in parallel via `PFQCRQ1` from `leader(h, v)` and `2` randomized seed relays (retrying remaining seeds if needed). When the leader is honest, direct leader pull bounds worst-case delivery to `4Δ` (`1Δ` header + `1Δ` grace + `2Δ` RTT pull) even if `f` seeds are Byzantine.
   - *Payload relay (`<= 3 MB` `BV7` type 10):* Disseminate over two deterministic interior-disjoint fanout-5 depth-3 trees (`1 + 5 + 25 + 125 = 156 >= 100`, `10` level-1 peers, `30 MB` leader egress, `<= 3Δ` nominal). Peers pull via `BV7` type-9 in parallel from `leader(h, v)` and randomized `PrepareQC` signers after `pull_grace_payload(v) = 1.5 × Δ_net_est × 2^rotation_epoch(v)` (`<= 4.5Δ` adversarial).
   - *Leader egress at `n = 100`:* Worst-case egress is `62.6 MB` on a view-0 block (`30 MB` payload + `11.2 MB` `PFPROP1` + `10.7 MB` `PrepareQC` + `10.7 MB` `PrecommitQC`, `~0.50 s` on 1 Gbps) and `84.0 MB` on a view-change block (adding `21.4 MB` for `TC`, `~0.67 s` on 1 Gbps). Every message fits inside the `4 MiB` `PFFRM1` frame cap.

### 2.2 Deterministic Pacemaker and View-Change Wait

1. **Unified `Δ_net_est` parameters and adversarial `T_f_adv` budget:**
   - `Δ_net_est`: genesis/governance nominal one-way WAN delay estimate, default `500 ms`. This measures message propagation separately from R50's `10,000 ms` NTP wall-clock skew bound.
   - `base_Δ_vc`: `7 × Δ_net_est = 3,500 ms` for `n >= 16` (`4Δ` adversarial `TC` delivery + `1Δ` direct `PFQC1` push + `2Δ` parallel body fetch), or `4 × Δ_net_est = 2,000 ms` for direct-unicast `n < 16` committees.
   - `base_body_fetch_ext`: `3 × Δ_net_est = 1,500 ms` maximum extension for an in-flight body fetch (`= view_timeout(v) / 10`).
   - `T_f` vs. `T_f_adv` (at `Δ = 500 ms` and `n = 100`):
     - *Nominal `T_f`:* `3Δ` payload tree (`1,500 ms`) + execution (`1,000 ms`) + `2` voting phases (`2 × (2Δ cert + 1Δ vote)` = `3,000 ms`) + `3` remote signer calls (`~105 ms` p95, `~360 ms` p99) = `~5,605 ms` (`<= 6,000 ms`).
     - *Adversarial `T_f_adv`:* `4.5Δ` fallback payload (`2,250 ms`) + execution (`1,000 ms`) + `2` voting phases under `4Δ` fallback (`2 × (4Δ cert + 1Δ vote)` = `5,000 ms`) + `360 ms` p99 signing = `8,610 ms` (`<= 9,000 ms`).
   - `base_view_timeout`: `15,000 ms` (replacing legacy R8's `30,000 ms`). At `rotation_epoch = 0` and `Δ = 500 ms`, `base_Δ_vc (3,500 ms) + base_body_fetch_ext (1,500 ms) + T_f_adv (9,000 ms) = 14,000 ms`, leaving `+1,000 ms` headroom even under adversarial relay fallback (`+4,000 ms` nominal).
   - `Δ_tc_wait(v) = view_timeout(v) / 4` (`3,750 ms` at `rotation_epoch = 0`): wait before honest peers route fallback `PFTMOV1(h, v)` to `leader(h, v + 2)`.
2. **Deterministic bounded-stride unbounded exponential backoff:** Cap the backoff stride at `epoch_stride = min(f + 1, 8)` views (`3` views = `45 s` at `n = 7`; `8` views = `120 s` max before first doubling at `n = 100`, avoiding a `510 s` stall across `34` views while preventing `2^f` explosion across `f` crashed leaders). Remove R8's untested extra-timeout asymmetry for prepared voters, and compute all timers strictly from consensus-synchronized view state (`view` resets to `0` on commit):
   ```text
   epoch_stride          = min(f + 1, 8)
   rotation_epoch(v)     = floor(v / epoch_stride)
   view_timeout(v)       = base_view_timeout × 2^rotation_epoch(v)     // 15,000 ms × 2^k
   Δ_vc(v)               = base_Δ_vc × 2^rotation_epoch(v)             //  3,500 ms × 2^k (n >= 16)
   body_fetch_ext(v)     = base_body_fetch_ext × 2^rotation_epoch(v)   //  1,500 ms × 2^k
   Δ_tc_wait(v)          = view_timeout(v) / 4                         //  3,750 ms × 2^k
   pull_grace_cert(v)    = Δ_net_est × 2^rotation_epoch(v)             //    500 ms × 2^k
   pull_grace_payload(v) = 1.5 × Δ_net_est × 2^rotation_epoch(v)       //    750 ms × 2^k
   ```
   When actual post-GST delay exceeds `Δ_net_est`, `rotation_epoch` increments every `epoch_stride` views and doubles every timer unboundedly (saturated at `u64::MAX`, with an operator alert past `300,000 ms`), satisfying HotStuff Theorem 4. Across `f = 33` consecutive crashed leaders at `n = 100`, `rotation_epoch` reaches `floor(33 / 8) = 4` (`16×` backoff) rather than `2^33`. If sustained WAN delay exceeds `500 ms`, governance raises `Δ_net_est` on-chain so heights do not repeatedly pay the initial `epoch_stride` delay.
3. **Immediate TC broadcast, `Δ_vc(v)` wait, and parallel body fetch:**
   - Upon forming `TC(h, v - 1)`, `leader(h, v)` disseminates `TC(h, v - 1)` immediately before starting `Δ_vc(v)`.
   - Honest validators receiving `TC(h, v - 1)` advance to view `v`, reset their view timer, and push any verified `Prepare` QC (`locked_qc` or `high_qc`) with `view > tc.high_qc.view` to `leader(h, v)` via `PFQC1`.
   - `leader(h, v)` waits `Δ_vc(v)` before proposing, **skipping the wait whenever `tc.high_qc.view == v - 1`**. If a strictly higher verified `Prepare` QC arrives during `Δ_vc(v)`, `leader(h, v)` fetches its body in parallel (`BV7` type 9/10) from `>= f + 1` signers (bounded by `body_fetch_ext(v)`) and MUST re-propose that block with `proposal.valid_qc`.
4. **Two-phase liveness after GST and three-phase upgrade path:**
   - Suppose one honest validator `u` locked on `PrepareQC(h, v_1, B)` and was excluded from `TC(h, v - 1)`. Once `rotation_epoch` reaches `Δ_vc(v) >= 7Δ` and `view_timeout(v) - Δ_vc(v) - body_fetch_ext(v) >= T_f_adv`, `u` receives `TC(h, v - 1)` within `<= 4Δ`, pushes `PrepareQC(h, v_1, B)` within `1Δ`, and `leader(h, v)` fetches the body within `<= 2Δ + body_fetch_ext(v)` and re-proposes `B`, enabling commit in view `v`.
   - Two-phase finality trades optimistic responsiveness after crashed leaders for lower steady-state latency today. Before freezing the v2 wire format, engineering SHOULD benchmark non-pipelined Basic HotStuff (Algorithm 2) against two-phase `Δ_vc` on WAN; Post Fiat also preserves an upgrade path to pipelined three-phase HotStuff (Algorithms 3–4) once SP1 egress guests support pipelined headers.

### 2.3 Precommit Fan-Out, View-Change Routing, and Queue `Q`

1. **All-`n` `prepareQC` fan-out (replaces R13 subset precommit):** Upon forming `prepareQC` from `q` valid `Prepare` votes, `leader(h, v)` sends `prepareQC` to all `n` active validators via the Section 2.1 `f + 1`-seeded certificate relay while keeping early-quorum `q`-vote wait termination.
2. **Stateless precommit with parallel body fetch (replaces R14 local-prepare reload):** Any active validator receiving a valid `prepareQC(h, v, B)` MAY lock and sign `Precommit(h, v, B)` without a prior local `Prepare` vote. If `proposal_payload` is missing, the validator fetches it in parallel (`BV7` type 9/10) from `>= f + 1` of the `q` signers (at least `q - f >= f + 1` honest signers persisted it before voting `Prepare`), verifies deterministic execution (`state_root`, `effects_root`), runs R16, and requests `SignerGuard v3` authorization.
3. **Star view-change routing, `TimeoutAmplifyV1`, and safe silent-leader fallback:**
   - *Star routing:* On timer expiry at `(h, v)`, each validator sends compact `PFTMOV1(h, v)` directly to `leader(h, v + 1)`.
   - *Rate-limited `TimeoutAmplifyV1`:* Wire layout: `TimeoutAmplifyV1 = (domain, height, view, CompactVoteSet[f + 1])` (`~157 KB` at `n = 100`, where `34 × 4,627 B = 157,318 B`). Once `leader(h, v + 1)` collects `f + 1` valid `PFTMOV1(h, v)` votes without yet forming `TC(h, v)`, it sends one `TimeoutAmplifyV1` bundle via the Section 2.1 certificate relay. Peers verify at most one bundle per `(height, view)` and immediately send `PFTMOV1(h, v)` to `leader(h, v + 1)` in 1 RTT.
   - *Safe silent-leader fallback:* If `leader(h, v + 1)` disseminates neither `TimeoutAmplifyV1(h, v)` nor `TC(h, v)` within `Δ_tc_wait(v)`, honest validators forward compact `PFTMOV1(h, v)` directly to `leader(h, v + 2)` in `O(n)` messages. `leader(h, v + 2)` aggregates and disseminates `TC(h, v)`. Upon receiving `TC(h, v)` from either leader, honest validators enter view `v + 1` and **MUST wait at least `Δ_vc(v + 1) + body_fetch_ext(v + 1) + 4 × Δ_net_est × 2^rotation_epoch(v + 1)`** (`7,000 ms × 2^k` at `n >= 16`, covering full `4Δ` adversarial `PFPROP1` delivery) before signing `PFTMOV1(h, v + 1)` to `leader(h, v + 2)`. This halves dwell on a dead leader without locking out an honest `leader(h, v + 1)` completing `Δ_vc(v + 1)`. All-peer compact `PFTMOV1` broadcast triggers only if `leader(h, v + 2)` is also silent for `Δ_tc_wait(v)`.
4. **Event-driven header echo register with conflict pull and `24n` Queue `Q`:**
   - *Header echo register:* Maintain one non-droppable register per height outside R11's droppable queues holding the highest verified `TC`, `PrepareQC`, and `PrecommitQC`. Emit compact `(height, view, tc_id, high_prepare_qc_id, precommit_qc_id)` headers immediately upon every update, backed by a `2 s` anti-entropy timer (adapted from `arXiv:2009.04987` Alg. 1 line 28 without raw PQ byte flooding).
   - *Conflict-pull invariant:* Whenever an echo header advertises a `precommit_qc_id` or `high_prepare_qc_id` differing from the local register at equal view — or any distinct `precommit_qc_id` at the same height regardless of view — the receiver immediately issues a rate-limited `PFQCRQ1` pull, persists both QCs on conflict, and fires Kind 3 detection and `consensus_safety_halt`.
   - *Validator-indexed Queue `Q` (`24n` slots):* Buffer out-of-order `PFPROP1` and `PFVOTE1` messages while their referenced `tc_id` or `BV7` type-10 payload is fetched (per `arXiv:2009.04987` Alg. 2). For each `(validator_id, phase)` across `3` phases (`Proposal`, `Prepare`, `Precommit`), enforce strict per-validator quota isolation and retain up to `2` messages per view for the **top `W = 4` highest views** within `[v_local, v_local + max(4, f + 1)]`, evicting strictly older views first. Total capacity stays bounded at `2 × 4 × 3 × n = 24n` slots (`2,400` at `n_max = 100`), with garbage collection evicting unresolved entries after `2 × view_timeout(v)`.

### 2.4 Heartbeats, Bounded Loop Exit, and Client Finality

1. **Chain-ratified heartbeat eligibility (replaces R10 local observation timer):** `chain_heartbeat_interval_ms` is a genesis/governance chain parameter (default `300,000 ms`, not a per-node CLI flag). An empty heartbeat at `h >= heartbeat_block_activation_height` is valid iff `proposal.block_time_ms >= parent.block_time_ms + chain_heartbeat_interval_ms`, making eligibility deterministic from committed parent `block_clock` across loop voters, transport-only voters, and replay. Live proposals retain R50's shared `BLOCK_TIME_MAX_FUTURE_DRIFT_MS = 10,000 ms` bound for NTP wall-clock skew.
2. **Bounded consecutive `tick_error` exit (closes V14):** After `MAX_CONSECUTIVE_TICK_ERRORS = 5` consecutive tick failures over `>= 10 s`, stop refreshing the loop heartbeat file, fail readiness, and exit non-zero so `systemd` restarts the validator immediately.
3. **Cryptographic client finality:** Institutional RPC clients and SDKs confirm finality by verifying `CanonicalConsensusV2CommitV1` (`precommit_qc` against trusted `committee_root`) locally or cross-checking `f + 1` independent validator RPCs, rather than relying solely on one node's `rpc_finality_timeout` (R48, which stays `120 s` even when exponential view backoff exceeds `120 s`).

---

## 3. Target Isolated Signer Kernel (`SignerGuard v3`, `Target — Unbuilt`)

### 3.1 Durable Safety State Schema vs. Ephemeral Runtime Cache

Only `SignerSafetyStateV3` is persisted atomically before any signature leaves the signer (temp-file + fsync + rename + dir-sync locally, or Raft log diff under Section 4.3: `~512 B` per steady-state vote transition, and `~259 KB` on infrequent R32 `validator_registry_update` epoch changes at `n = 100` where `100 × 2,592 B` ML-DSA-87 pubkeys = `259,200 B`). `SignerRuntimeCache` is ephemeral in-enclave RAM:

```text
enum ConsensusPhase { Proposal = 0, Prepare = 1, Precommit = 2, Timeout = 3 }

// Durable state persisted before every signature (~512 B diff per transition)
SignerSafetyStateV3 {
    chain_domain:        ConsensusV2Domain,        // chain_id, genesis_hash, protocol_version
    committee_epoch:     u64,                      // active verified roster epoch
    committee_root:      H384,                     // SHA3-384 roster digest
    active_committee:    Vec<CommitteeMemberKey>,  // verified pubkeys + scheme tags
    min_height_floor:    u64,                      // monotonic --min-height floor
    last_voted_height:   u64,                      // highest height signed
    last_voted_view:     u64,                      // highest view signed at last_voted_height
    last_voted_phase:    Option<ConsensusPhase>,   // strict: Proposal < Prepare < Precommit < Timeout
    proposed_in_view:    Option<(u64, u64, H384)>, // (height, view, block_id) proposed
    prepared_in_view:    Option<(u64, u64, H384)>, // (height, view, block_id) prepared
    locked_qc_height:    u64,                      // height of current durable lock
    locked_qc_view:      u64,                      // view of locked Prepare QC
    locked_block_hash:   Option<H384>,             // block_id of locked Prepare QC
    high_qc_height:      u64,                      // highest verified Prepare QC height
    high_qc_view:        u64,                      // highest verified Prepare QC view
    high_qc_block_hash:  Option<H384>,             // block_id of high_qc
    last_timeout_record: Option<(u64, u64, H384)>, // (height, view, canonical_timeout_digest)
}

// Ephemeral in-enclave memory only (capped at 64 MiB; excluded from Raft WAL)
SignerRuntimeCache {
    verified_certs:      LruMap<(H384, H384), VerifiedCertBytes>, // verified headers + QC bytes; active-height entries pinned
}
```

### 3.2 Serialized Signer Authorization Rules

Every consensus signing request passes through one serialized transition inside `SignerGuard v3`:

1. **Domain, committee, multi-epoch catch-up, and floor check:** Reject mismatching `chain_domain`, `committee_epoch`, or `committee_root`, or `height < min_height_floor`. Updating `(committee_epoch, committee_root, active_committee)` requires a verified `Precommit` QC from the current `active_committee` committing the `validator_registry_update` block. A validator recovering from a partition spanning multiple R32 committee rotations replays each intermediate epoch-change `Precommit` QC into `SignerGuard v3` in order; archive peers and signed snapshots retain all epoch-change `Precommit` QCs indefinitely so dormant signers are never stranded.
2. **Strict lexicographic monotonicity, parent extension, and certified-only height/view advances:**
   - **Lexicographic monotonicity (HotStuff Appendix B.1):** Refuse any signing request with **`(req.height, req.view) < (last_voted_height, last_voted_view)`** (`validator_signer_stale_round`) across all phases.
   - For `req.height > last_voted_height`: require (a) a verified `Precommit` QC for `req.height - 1` signed by `>= q` active committee members (or `req.height == 1`), (b) for `Proposal` and `Prepare`, `req.parent_block_id == precommit_qc(req.height - 1).block_id` (enforcing cross-height parent extension), AND (c) either `req.view == 0`, a verified `TC(req.height, req.view - 1)`, a verified `PrepareQC(req.height, req.view, B)`, or (for `ConsensusPhase::Timeout` only) a verified `TimeoutAmplifyV1(req.height, req.view)`. Verified height advances reset height-local fields (`proposed_in_view`, `prepared_in_view`, `locked_qc_*`, `high_qc_*`).
   - For `req.height == last_voted_height` and `req.view > last_voted_view`: require a verified `TC(h, req.view - 1)`, a verified `PrepareQC(h, req.view, B)` (for stateless precommit), or (for `ConsensusPhase::Timeout` only) a verified `TimeoutAmplifyV1(h, req.view)`. Whenever `TC(h, req.view - 1)` carries `tc.high_qc == Some(qc)` with `qc.view > high_qc_view`, update `high_qc_*` from `qc`. Uncertified view jumps are refused, retiring legacy R25's 28,800-step allowance for Consensus v2.
3. **Strict phase ordering and same-round uniqueness:** Within `(h, v)`, phase order is strictly `Proposal (0) < Prepare (1) < Precommit (2) < Timeout (3)`. A validator MUST NOT sign `Precommit` after signing `Timeout` in the same `(h, v)`. Conflicting digests in the same `(h, v, phase)` return `validator_signer_double_sign`.
4. **Unconditional `valid_qc` verification, mandatory locked-voter QC binding, and `safeNode` (`Proposal` and `Prepare`):**
   - Check `SignerRuntimeCache.verified_certs` first so each `(cert_id, committee_root)` is signature-verified at most once per view.
   - **Unconditional `valid_qc` consistency (HotStuff Alg. 2):** Regardless of lock state, whenever `proposal.valid_qc == Some(qc)`, verify `qc` is a valid `Prepare` QC for `(h, qc.view < req.view, req.block_id)` and update `high_qc_*` if `qc.view > high_qc_view`.
   - **Lock check and mandatory QC binding (closes Kind 2 false-conviction path):** Whenever `locked_qc_height == h` and `locked_block_hash == Some(B_lock)` with `req.view > locked_qc_view`:
     - If `req.block_id ≠ B_lock`, refuse (`validator_signer_lock_violation`) unless `proposal.valid_qc == Some(qc)` with `locked_qc_view < qc.view < req.view`.
     - If `req.block_id == B_lock`, require a verified `Prepare` QC `qc` for `(h, qc.view, B_lock)` with `locked_qc_view <= qc.view < req.view` (supplied via `proposal.valid_qc` or `tc.high_qc`) so the `Prepare` preimage binds `Some((qc.view, H384(qc)))` and **never** binds `None` while locked. Because `locked_qc_view` is strictly monotonic within height `h`, an honest validator that precommitted `B_1` at `v_1` and later statelessly precommitted `B_2` at `v_mid > v_1` can never be coerced into signing `Prepare(h, v_2, B_2)` with `valid_qc == None` or `valid_qc_view <= v_1`.
   - For `Proposal (0)`: at `v > 0`, if `tc.high_qc == Some(tqc)` and no strictly higher verified `proposal.valid_qc` is supplied, require `req.block_id == tqc.block_id`. Persist `proposed_in_view = Some((h, v, req.block_id))`, `last_voted_view = v`, `last_voted_phase = Some(Proposal)`.
   - For `Prepare (1)`: if `proposed_in_view == Some((h, v, B_prop))`, require `req.block_id == B_prop`; verify the `Prepare` vote preimage binds `opt(valid_qc_view, H384(valid_qc_id))` matching the verified unlocking or lock-carrying QC; persist `prepared_in_view = Some((h, v, req.block_id))`, `last_voted_view = v`, `last_voted_phase = Some(Prepare)`.
5. **Same-view block equality and lock update (`Precommit`):**
   - Require a verified non-nil `Prepare` QC for `(h, v, req.block_id)` signed by `>= q` active committee members.
   - If `prepared_in_view == Some((h, v, B_prep))`, require `req.block_id == B_prep` (`validator_signer_phase_mismatch`).
   - Refuse if `locked_qc_height == h` and (`v < locked_qc_view` or (`v == locked_qc_view` and `locked_block_hash ≠ Some(req.block_id)`)).
   - Persist `locked_qc_height = h`, `locked_qc_view = v`, `locked_block_hash = Some(req.block_id)`, `high_qc_* = (h, v, req.block_id)`, `last_voted_view = v`, `last_voted_phase = Some(Precommit)` before signing.
6. **Idempotent timeout retry with `high_qc` floor (closes R18 dead-end):** Verify any cited `high_qc` against `active_committee`. Whenever `high_qc_height == h` and `high_qc_block_hash.is_some()`, forbid `cited_high_qc == None` and require `cited_high_qc.view >= max(locked_qc_view, high_qc_view)`. Persist `last_timeout_record = Some((h, v, canonical_digest))`, `last_voted_view = v`, `last_voted_phase = Some(Timeout)`. Retrying `(h, v)` with the exact same `canonical_digest` while `last_voted_height == h` and `last_voted_view == v` deterministically re-signs and returns the vote.

### 3.3 Formal Verification Targets (`formal/lean/` — Planned Phase 1 Deliverables)

These Lean 4 theorems are planned Phase 1 verification deliverables, not completed proofs:
- Extend `formal/lean/consensus-v2` to prove safety, single-`high_qc` TC soundness, and post-GST view-synchronization overlap (`Δ_vc >= 7Δ`, `body_fetch_ext`, `TimeoutAmplifyV1`, safe silent-leader fallback, and event-driven echo).
- Extend `formal/lean/validator-signer-guard` to prove `guard_rejects_view_regression`, `guard_parent_extension`, `guard_proposal_prepare_precommit_agreement`, unconditional `valid_qc` and `high_qc` consistency, mandatory locked-voter QC binding (zero Kind 2 false convictions), `guard_locked_qc_safety` independent of TC/TimeoutAmplify parsing, strict `Precommit < Timeout` ordering, crash/restart persistence invariance, certified-only advances, and idempotent timeout re-signing.

---

## 4. Target Remote Custody, Raft HA, and Key Separation (`Target — Unbuilt`)

### 4.1 Authenticated Remote Signer and Failover Lease

1. **Transport security:** Mutual TLS 1.3 over a private management VLAN enforcing hybrid PQ-classical key exchange (`X25519MLKEM768`) and pinned ML-DSA-87 client/server certificates. Plaintext TCP is forbidden.
2. **Single-validator cluster isolation:** Each Raft signer cluster serves strictly one `(validator_id, chain_domain)` and rejects any unpinned client certificate.
3. **Decoupled BFT consensus vs. FastPay/FastSwap clusters:** BFT consensus signing (`SignerGuard v3`) runs on its own dedicated keypair and signer Raft group. FastPay, FastSwap (`lanes.wal`), and external-lane checkpoints (open point O9, Section 10) run on a separate `Committee` keypair and dedicated signer group so bursty fast-lane traffic does not contend with or expand the consensus enclave TCB.
4. **Raft-committed active-client lease (prevents standby view poisoning across Raft elections):** Primary and hot-standby validator daemons hold distinct pinned mTLS client certificates (`client_id`). The Raft signer cluster arbitrates a short active-client lease (`active_lease_ttl = 1,500 ms`, renewed in leader memory every `500 ms` to avoid idle WAL fsync churn). Active-client lease grants and `client_id` ownership transitions commit durably to the Raft log with a monotonic `active_lease_epoch`, and a newly elected Raft leader enforces a mandatory `1,500 ms` grace window before granting ownership to a different `client_id`. The standby runs in passive sync mode and may acquire the lease — and submit `Proposal` or `Timeout` requests — only after the primary's lease expires. Stale-lease requests from a demoted or partitioned primary fail immediately with `validator_signer_lease_lost`, triggering clean passive resynchronization without V14 process exits.
5. **Canonical `PFSRPC1` wire envelope and binary gate:** Canonical binary frame: `PFSRPC1 = (magic[7], version: u8, client_id: H256, active_lease_epoch: u64, msg_type: u8, prewarmed_cert_ids: Vec<H384>, payload_bytes: Vec<u8>)`, where `msg_type` enumerates `1 = Describe`, `2 = PrewarmCert`, `3 = SignConsensus`, `4 = AcquireLease`, `5 = RenewLease`, and `6 = UpdateCommittee` (exact payload byte layouts live in the Phase 1 wire spec). Bounds: max request `2 MiB`, max response `64 KiB`, max 32 connections, default deadline `15 s` (capped at `120 s`). Production release binaries compile out `--unsafe-devnet-file-signer` and `--unsafe-devnet-json-storage`.

### 4.2 Remote Signing Latency Budget and Compact Raft WAL

Full `315–630 KB` PQ certificates are excluded from the durable Raft log. Leader and followers verify QCs in enclave RAM (storing verified headers and bytes in `SignerRuntimeCache.verified_certs`) and replicate `SignerSafetyStateV3` diffs (`~512 B` per steady-state vote; `~259 KB` on infrequent R32 committee rotations at `n = 100`). To keep cross-AZ QC transfer off the critical signing path, the active validator daemon asynchronously pre-warms each verified `PrecommitQC`, `TC`, or `PrepareQC` in parallel to all `2f_s + 1` signer enclaves on network arrival, falling back to leader-to-follower RAM push over 10 Gbps cross-AZ VLAN on a cache miss. The `64 MiB` target cache pins verified QCs for the active `(last_voted_height, >= last_voted_view)` so adversarial pre-warming traffic cannot evict live-view certificates. Because programmable FIPS 140-3 HSMs rarely run Raft and QC verification natively, stateful signer nodes run `SignerGuard v3` + Raft inside TPM 2.0-backed confidential VMs (AMD SEV-SNP or Intel TDX) invoking a FIPS 140-3 HSM/PKCS#11 ML-DSA-87 signing primitive (or inside attested enclaves where HSM ML-DSA-87 firmware is unavailable). The table below sets **illustrative pre-benchmark engineering targets (not measured hardware numbers)**; Phase 2 benchmarks on target hardware at `n = 100` (`q = 67`) calibrate these targets alongside `base_view_timeout`, `T_f`, and the cache cap:

| Stage | Target p95 | Scaling / Cache-Miss Basis |
| --- | --- | --- |
| Private VLAN hybrid PQ-mTLS (`X25519MLKEM768`) persistent RTT | `2 ms` | Persistent session; handshake amortized |
| Leader enclave `SignerGuard v3` check (pre-warmed cache hit) | `3 ms` | Cache miss at `n = 100` (`q = 67`): `+4 ms` across 6 threads |
| Follower enclave check (parallel across `f_s` peers, cache hit) | `3 ms` | Cache miss: `+10 ms` p99 cross-AZ QC fan-out (`<= 1.20 MiB` on 10 Gbps) + verify |
| `2f_s + 1` Raft compact-diff (`~512 B`) quorum append + fsync | `10 ms` | Same-region multi-AZ quorum (`2-of-3` or `3-of-5`) |
| `f_s` peer attestation verify + HSM/enclave ML-DSA-87 sign | `12 ms` | `1–2` peer verifies (~1 ms) + HSM/enclave ML-DSA-87 sign (~8–11 ms) |
| Canonical `PFSRPC1` request framing & dispatch | `5 ms` | Compact hash-referenced request on pre-warmed hit |
| **Target total remote signing latency** | **`35 ms` p95** (`<= 120 ms` p99) | `3` sequential signer calls per block (~105 ms p95 total); p99 covers cache-miss cross-AZ fan-out |

### 4.3 Stateful-Majority Raft Cluster and Key Custody

1. **Configurable `2f_s + 1` stateful cluster:** Support configurable `2f_s + 1` Raft signer clusters: `3` nodes (`f_s = 1`, `2-of-3`) minimum for devnet and `5` nodes (`f_s = 2`, `3-of-5`) standard for institutional production so one planned upgrade plus one unplanned hardware outage does not interrupt signing. All `2f_s + 1` production nodes run stateful hardware anti-rollback (TPM 2.0-backed confidential VM with FIPS 140-3 HSM signing primitive, or FIPS 140-3 L3 ML-DSA-87 HSM) so a correlated cloud reboot cannot cause bootstrap deadlock.
2. **Honest 1-of-N custody profile and R32 DKG migration path:** Commercial FIPS 140-3 Level 3 HSMs with native ML-DSA-87 firmware remain scarce today, so attested confidential enclaves or HSM-backed VMs run behind `SignerBackend`. Copying a full private key into `2f_s + 1` nodes creates a 1-of-N confidentiality boundary; spreading full-key copies across multiple TEE vendors would widen extraction risk to the weakest vendor rather than reduce it. Interim full-key replication therefore uses a single vetted stateful HSM or single hardened TPM-backed enclave vendor across isolated physical/AZ fault domains, with memory zeroization on exit and 90-day key rotation (R32). Plaintext keys never touch operator workstations or host disks; keys generate inside the primary enclave/HSM with non-exportable policy and transfer sealed over mutually attested PQ-mTLS pinned to exact measurement hashes. **Threshold PQ MPC migration:** Once NIST/IETF standardize threshold ML-DSA-87 MPC, clusters migrate via a clean R32 on-chain key rotation and distributed key generation (DKG) ceremony verified on-chain before cutover, archiving the retired key and allowing heterogeneous TEE/HSM vendors to strengthen threshold security. The genesis-registered SLH-DSA fallback key stays offline.
3. **Membership-bound Quorum Commit Attestation, NV endurance, and dual-PCR rolling upgrades:**
   - Each of the `2f_s + 1` nodes holds a unique hardware-attested peer identity key. To preserve hardware TPM 2.0 NV flash endurance, stateful nodes increment hardware NV monotonic counters on `raft_conf_epoch` changes, `raft_term` elections, and periodic Raft checkpoints rather than per signature, while enforcing strict per-entry `raft_log_index` monotonicity across the `f_s + 1` Raft quorum.
   - **Quorum Commit Attestation preimage:** To authorize a signature, at least `f_s` distinct follower enclaves in the latest committed `ConfChange` membership validate the `SignerGuard v3` transition locally, persist the compact Raft diff, and sign:
     ```text
     (pinned_cluster_id, raft_conf_epoch, active_peer_set_hash, raft_term, raft_log_index, new_state_hash, signing_digest)
     ```
   - Before releasing any ML-DSA-87 signature, the leader verifies `>= f_s` distinct peer attestations against pinned PCR/measurement hashes, matching `raft_conf_epoch` and `active_peer_set_hash`, and strict monotonic `(raft_term, raft_log_index)` order. Removed peer keys are permanently revoked upon `ConfChange` commit.
   - **Zero-downtime dual-PCR rolling upgrades:** To patch signer binaries without breaking mutual attestation, operators install a dual-PCR measurement allowlist signed by operator/release threshold keys (`[old_pcr, new_pcr]`), roll nodes one by one (`<= f_s` offline at once), and commit a cleanup allowlist removing `old_pcr` once all `2f_s + 1` nodes run `new_pcr`.
   - *Trust boundary:* Under hardware/TEE integrity, this prevents unilateral double-signing by a buggy or host-compromised Raft leader; it does not replace mathematical threshold-MPC protection against hardware side-channel extraction. A standalone formal specification and external audit of the attestation and `ConfChange` state machine MUST precede mainnet.

### 4.4 Failover, Node Replacement, and Cutover Migration

1. **Raft leader fencing:** Leader leases (`lease_ttl = 1,500 ms`, heartbeat `300 ms`) gate `PFSRPC1` admission; lease loss immediately returns `validator_signer_quorum_lost`.
2. **Safe single-node replacement:** To replace 1 failed node in a `3`- or `5`-node cluster: (a) commit a Raft `ConfChange` incrementing `raft_conf_epoch`, updating `active_peer_set_hash`, and permanently revoking the removed peer's identity key across the surviving quorum; (b) if the failed enclave cannot produce a cryptographically attested decommissioning/destruction receipt, immediately execute an on-chain R32 validator key rotation so no lost or stolen host retains valid signing authority; (c) boot the replacement enclave, verify its hardware PCR measurement, transfer the sealed key and current Raft snapshot over mutually attested PQ-mTLS from the leader enclave, and commit the `ConfChange` adding the replacement peer.
3. **Quorum-loss recovery (`>= f_s + 1` lost) and key rotation:** Do not force-bootstrap surviving nodes until all lost enclaves are cryptographically decommissioned/destroyed (or replaced via on-chain R32 key rotation) and the new cluster's `--min-height` is set to `>= H_c + 2`, where `H_c` is the highest committed chain height across `>= q` peers (skipping the in-progress height `H_c + 1` where a lost signer may already have voted). On registry key rotation (R32), provision a fresh `2f_s + 1` signer group at effective height `R + 1` and archive the retired group.
4. **Planned cutover migration (`v2` to `v3`):** (a) Stop and fence legacy validator and signer processes and verify zero active connections (aborting safely back to fenced state if any step fails before step (e)); (b) drain in-flight `lanes.wal` reservations; (c) run `postfiat-node signer-migrate-v3` verifying the active committee roster via `Precommit` QC chain from genesis (or governance-pinned checkpoint) and reconciling `state.json` v2 marks, `consensus_v2_store` `locked_qc` files, and per-`(h, v, validator)` `vote_locks.rs` (R17) records into a signed `SignerSafetyStateV3` bootstrap snapshot with `--min-height = max(H_c + 2, highest_mark + 1)`, migrating `lanes.wal` separately into the dedicated fast-lane signer group; (d) initialize all `2f_s + 1` consensus enclaves and confirm quorum attestation on `describe`; (e) switch the validator daemon to `PFSRPC1`.

### 4.5 Key Separation, Release Keys, and Hygiene

1. **Unconditional `Link` key separation:** Promote the `new-devnet-accounts` `Link` key (`#568`, `#596`) to mandatory across all builds so P2P transport envelopes, Task Node proofs, and attendance votes sign locally and do not cross `PFSRPC1`.
2. **3-custodian release signing and `ExecStartPre` checks (closes V2, V5):** Split the 3 release keys across 3 independent human custodians on separate hardware tokens (`2-of-3` threshold), and add `ExecStartPre=/opt/postfiat/bin/postfiat-node release-manifest-verify ...` to every validator, signer, and RPC unit in `systemd/`.
3. **Closure of findings V3, V4, V6, V8–V13, V15, V16:** Align `upgrade` defaults with example paths (V3); include signer unit and revision check in `upgrade` health gate (V4); refuse `upgrade --check --rotate-keyset` (V6); write key files with mode `0600` before rename (V8); enforce `0600` checks in release/rotation/uptime signing commands (V9); build handler rejections from cached status (V10); update emergency rotation runbook and block `validator-key-stage` on signer-mode data dirs (V11); unify static example signer unit names (V12); separate `record_pending` rename vs. dir-sync failure reporting (V13); add `external-lane-checkpoint-signing` to `DEFAULT_BACKUP_EXCLUDES` (V15); remove the 1 MiB cap on backup key scans (V16).

---

## 5. Target Accountable Safety and Slashing (`Target — Unbuilt`)

Following Sheng et al. (`arXiv:2010.06785`, ACM CCS 2021), Post Fiat enforces verifiable forensic attribution across BFT consensus and fast-lane settlement without liveness-dependent live-chain challenge timers. **Rollout gate:** Section 3 (`SignerGuard v3`) and Section 4 (remote hardware custody, key separation, 3-custodian release keys, zero `plaintext_key_file` custody in R33) MUST be deployed and verified before economic bond slashing activates.

### 5.1 Self-Contained Equivocation Proofs (Kinds 1–4)

Every proof is bound to `ConsensusV2Domain` and `roster_epoch[e_h]` and verified against committed committee public keys. Every honest validator persists and retains for `T_unbond` any `Prepare` QC it cites in `proposal.valid_qc` before signing `Prepare`, and every `Prepare` vote binds **`opt(valid_qc_view, H384(valid_qc_id))`** (mandatory whenever locked per Section 3.2 item 4). To keep normal commit frames compact (`<= 630 KB` at `n = 100`, avoiding `4 MiB` frame breaches at `14 QCs`), `CanonicalConsensusV2CommitV1` embeds only `prepare_qc` and `precommit_qc`; multi-QC Kind 3 walk-back proofs assemble out-of-band via chunked `PFQCRQ1` requests or forensic bundles.

1. **Kind 1 — Same-Round & Same-View Conflict (`SameViewConflict`):** Two validly signed conflicting artifacts from one `validator_id` at the same `(height, view)`:
   - Same-phase conflict: two proposals (`block_1 ≠ block_2`), two `Prepare`/`Precommit` votes (`block_1 ≠ block_2`), or two `PFTMOV1` timeout votes with distinct `(high_qc_view, high_qc_block_id)`; OR
   - Cross-phase block conflict: `Proposal`, `Prepare`, or `Precommit` naming two different blocks (`block_1 ≠ block_2`) in the same `(h, v)`. (`Precommit(h, v, B)` paired with `Timeout(h, v)` is not Kind 1 equivocation, because an honest validator may legally precommit and then time out in the same view.)
   - *Soundness:* Self-contained; no honest validator running `SignerGuard v3` can produce any Kind 1 pair.
2. **Kind 2 — Cross-View Lock Violation (`LockViolation` — strictly self-contained for live Regime 1):** Pairs `Precommit(h, v_1, B_1)` and `Prepare(h, v_2, B_2, opt(valid_qc_view, valid_qc_id))` (`v_2 > v_1`, `B_2 ≠ B_1`) from one `validator_id`, valid whenever:
   - `opt(...) == None` (the voter's own signed vote attests no unlocking `Prepare` QC), OR
   - `valid_qc_view <= v_1` (immediately self-contained from the vote's signed header without fetching any QC), OR
   - the proof attaches the resolved `PrepareQC` matching `valid_qc_id` whose verified header has `view ≠ valid_qc_view`, `view <= v_1`, or `block ≠ B_2`.
   - *False-conviction protection:* Because Section 3.2 item 4 requires every locked signer to bind a verified `PrepareQC` with `valid_qc_view >= locked_qc_view` even after stateless lock updates to `B_2`, no honest validator can produce a Kind 2 pair. Live Regime 1 conviction uses zero challenge timers, so an offline or censored honest validator cannot be falsely convicted.
3. **Kind 3 — Conflicting Commit Forensics (`ConflictingCommitForensics`, closing fabricated-hash bypass):** Given two verified non-nil `Precommit` QCs (`QC_1` at `(h, v_1, B_1)` and `QC_2` at `(h, v_2, B_2)`, `B_1 ≠ B_2`, `v_1 <= v_2`):
   - **Case `v_1 == v_2`:** Every validator in `QC_1 ∩ QC_2` (`>= 2q - n >= f + 1`) committed Kind 1 double-voting.
   - **Case `v_1 < v_2` (Out-of-Band Walk-Back + Regime 2 Exoneration-by-Disclosure):** Never convict `QC_1 ∩ QC_2` directly, because an honest validator locked at `v_1` legally unlocks on `PrepareQC(h, v_2, B_2)`. Because `(QC_1, QC_2)` proves a safety violation occurred, automated egress halts immediately and enters out-of-band Regime 2 governance recovery. Walk backward from `PrepareQC(h, v_2, B_2)` along cited `(valid_qc_view, valid_qc_id)` links:
     - Whenever any validator in `PrepareQC(h, v_2, B_2)` or an intermediate walk-back `PrepareQC(h, v_k, B_2)` cites `None` or `valid_qc_view <= v_1`, every validator in `PrecommitQC(h, v_1, B_1) ∩ PrepareQC(h, v*, B_2)` (`>= 2q - n >= f + 1`) is convicted via self-contained Kind 2.
     - **Closing fabricated-hash immunity:** Live Regime 1 slashing uses strictly self-contained proofs with zero challenge timers. Only out-of-band Regime 2 governance recovery — triggered after a proven `(QC_1, QC_2)` fork has already halted automated bridge egress — uses exoneration-by-disclosure during a `7`-day forensic disclosure window before the recovery genesis patch activates. Within that window, every validator in `PrepareQC(h, v_2, B_2)` or an intermediate walk-back QC that cited a non-nil `(valid_qc_view, valid_qc_id)` with `valid_qc_view > v_1` MUST disclose the verified `PrepareQC` preimage matching `valid_qc_id` for `(h, valid_qc_view, B_2)` or face deterministic `100%` bond slashing. Because every honest validator persists any `valid_qc` it cites for `T_unbond` BEFORE signing `Prepare` (and `>= f + 1` honest signers retain any genuine `PrepareQC`), any honest validator or peer can publish the preimage, whereas a `>= q` cartel inserting a random preimage-less hash `R` cannot produce any matching `PrepareQC` and is slashed `100%`.
4. **Kind 4 — Fast-Lane & External-Lane Equivocation (`FastLaneConflict`, resolves O9):** Two validly signed conflicting `Committee`-key artifacts from one validator for the same `(lane_id, input_object_version)` in FastPay/FastSwap or the same `(lane_id, checkpoint_sequence)` with distinct state roots in external-lane checkpoints. Self-contained and verified against the active `Committee` roster epoch.

### 5.2 Security Bond, Unbonding Horizon, and Two-Regime Slashing

1. **On-chain Validator Security Bond and bridge egress cap:** Every active consensus and fast-lane `Committee` validator locks a governance-ratified minimum PFTL security bond (`bond_deposit`) before admission to `roster_epoch`. Exiting the committee or rotating keys (R32) submits `bond_unbond_request`, starting the `T_unbond` lock before `bond_withdraw` is permitted. **Bridge egress invariant:** Active bridge and SP1 egress rate limits summed over any rolling `T_unbond` window MUST stay `<= 0.5 × (2q - n) × bond_deposit` under governance-updated collateral caps, with automated egress throttling if slashable bond value drops below threshold. This bounds direct bridge-draining profit below the `100%` Regime 2 bond burn; off-chain or non-bridge double-spend exposure remains outside on-chain bond coverage and is managed by institutional counterparties via separate settlement credit limits.
2. **Time-based `T_unbond` window (compatible with on-demand blocks):** Define the forensic and unbonding horizon in committed `block_clock` time plus a modest block-progress floor:
   ```text
   T_unbond = max(21 days committed block_clock time, 1,000 blocks)
   ```
   A `21`-day window gives offline light clients and bridges time to detect forks; `1,000` blocks takes `~3.47 days` at `300 s` idle heartbeats and `< 2 hours` under active traffic, ensuring finality progressed without stretching idle unbonding to years.
   - **Evidence acceptance (`OR` matches `max`):** A Kind 1–4 proof for offense height `h_off` is accepted at execution height `h_exec` whenever `(block_time(h_exec) - block_time(h_off) <= 21 days)` OR `(h_exec - h_off <= 1,000)`.
   - **Bond withdrawal / R32 rotation lock (`AND` matches `max`):** `bond_withdraw` is refused until BOTH `>= 21 days` of committed `block_clock` time AND `>= 1,000` blocks have elapsed since the validator's last active epoch height.
3. **R12-exempt retention and bounded disk usage:** Inline transport detectors persist verified proofs and unlocking `Prepare` QCs atomically to `<data_dir>/equivocation-evidence/` (exempt from R12 height-16 pruning) for `T_unbond`. Capping retained unslashed proofs at `<= 1` per `(validator_id, kind)` across `n <= 100` validators and all 4 kinds bounds deduplicated equivocation-proof storage to `<= 250 MiB` (`100 × 4 × ~630 KB`). Retained unlocking `PrepareQC`s over `T_unbond` are bounded separately by view-change frequency (`<= 315 KB` per view-change height; e.g., `~3 GiB` at a 10% view-change rate over `100,000` blocks). Verified proofs gossip on a rate-limited priority channel (`<= 1` per `(validator_id, height, kind)` per peer).
4. **Automatic circuit-breakers on Kind 3 or Kind 4 conflicts:** Any bridge, SP1 egress verifier, or RPC client verifying two conflicting `Precommit` QCs `(QC_1, QC_2)` at height `h` — or conflicting finalized external-lane checkpoints — immediately halts automated egress and minting (`consensus_safety_halt`).
5. **Regime 1 — Sub-quorum equivocation (honest quorum `>= q` remains live):** Block execution verifies `equivocation_evidence_submit` within `T_unbond`, marks guilty validators `SlashedJailed`, removes them from `roster_epoch` at `h_exec + 1`, and burns `50%` of their locked PFTL bond. If eviction drops a production committee below `n' = 7` (`f = 2`), on-chain state emits a high-priority `committee_fault_tolerance_degraded` alert and promotes a pre-bonded standby validator when configured; if `n' < 4`, normal block production halts into emergency governance recovery mode. Kind 4 fast-lane equivocation slashes `50%` of the guilty validator's `Committee` bond (`100%` if conflicting fast-lane certificates finalized) and evicts it from the fast-lane committee.
6. **Regime 2 — Safety-violating coalition (`>= 2q - n` guilty, e.g., 4 of 6 at `q = 5`):** Because a safety-breaking coalition can block on-chain commits (`2n - 2q < q`), conviction does not wait for new blocks: (a) bridge, SP1, and RPC circuit-breakers halt value egress immediately; (b) honest observers export the deterministic `CanonicalEquivocationProofV1` bundle and execute Section 5.1 item 3's walk-back plus Regime 2 exoneration-by-disclosure to identify all `>= 2q - n` convicted validators; and (c) out-of-band governance fork recovery restarts the canonical chain with the guilty coalition evicted and `100%` of their locked PFTL bonds burned in the recovery state patch.

### 5.3 Deliberate Architectural Differences from Reference Literature

| Reference Literature Assumption | Post Fiat Target Design | Engineering Rationale |
| --- | --- | --- |
| Threshold Ed25519 / BLS (`O(1)` QC; HotStuff §3, Horcrux) | Concatenated ML-DSA-87 + offline SLH-DSA fallback in `q`-trimmed `CompactVoteSet` (`n_max = 100`) | Genesis post-quantum security is mandatory; threshold ML-DSA MPC is not yet NIST/IETF standardized. Stateful-majority `2f_s + 1` Raft attestation (Section 4.3) and `f + 1`-seeded dissemination (Section 2.1) cover custody and bandwidth until R32 DKG migration to PQ MPC. |
| Post-commit execution & pipelining (HotStuff Alg. 3/4) | Pre-vote deterministic execution and certified `state_root` (R14, R16) | Bridges, light clients, and SP1 egress guests require certified post-execution state roots inside finalized headers. Basic HotStuff (Alg. 2) benchmarking and pipelined 3-phase HotStuff remain explicit upgrade options (Section 2.2). |
| Dual `LOG_da` + `LOG_fin` with sleepy nodes (Neu, Tas, Tse `arXiv:2009.04987`) | Pure partially synchronous BFT finality (`LOG_fin` only) over permissioned registry | Institutional settlement cannot tolerate probabilistic longest-chain reorgs during partitions; halting finality safely under `> f` outages is the chosen CAP trade-off, paired with `n >= 7` committee sizing. |
| Continuous block stream (HotStuff) | On-demand blocks plus chain-ratified `block_clock` heartbeats (Section 2.4) | Avoids empty-block archive bloat under bursty institutional order flow. |
| Consensus-only signer (Horcrux) | Pre-sign storage guard (R16) plus isolated `Committee` signer group for FastPay/FastSwap `lanes.wal` | Protects coupled fast-lane settlement while keeping BFT liveness independent of fast-lane availability (Section 1.5) and keeping the consensus enclave TCB uncontended (Section 4.1). |

### 5.4 Acceptance Criteria and Verification Plan (`Target Architecture`)

Every Target Architecture section MUST pass these verification gates prior to mainnet launch, alongside an external cryptography and systems audit of the standalone enclave attestation specification, Raft failover, Sheng et al. (`arXiv:2010.06785`) forensic completeness, and slashing contracts:
- **Consensus & Liveness (Section 2):** Multi-node adversarial simulator (`n = 4, 6, 7, 16, 100`) verifying: (1) liveness under HotStuff §4.4 single-locked-validator scheduling; (2) resistance when `f` Byzantine peers blackhole interior relay nodes, withhold `Precommit`, withhold `proposal_payload`, or poison `PFTMOV1` with fabricated `high_qc_view`; (3) view recovery under `f` consecutive silent leaders at `n = 100` (`f = 33`), 1-RTT rate-limited `TimeoutAmplifyV1`, and safe silent-leader fallback without aborting honest `leader(h, v + 1)` during `Δ_vc`; (4) `f + 1`-seeded certificate and disjoint payload dissemination under scaled `pull_grace_*` timers staying within `<= 84.0 MB` leader egress, `<= 4 MiB` `PFFRM1` framing, `>= 2n` topology concurrency, and `24n`-slot highest-view Queue `Q`; (5) passing `scripts/check-lean-formal-proofs` on updated `formal/lean/consensus-v2`.
- **Signer Safety Kernel (Section 3):** Fault-injection suite verifying refusal of `(height, view)` regressions, cross-height parent-extension mismatches, cross-view `locked_qc` conflicts, unconditional `valid_qc` / `high_qc` mismatches, mandatory locked-voter QC binding after stateless lock updates, same-view `Proposal`/`Prepare`/`Precommit` mismatches, `Precommit`-after-`Timeout` refusals, uncertified height/view jump refusals, `TimeoutAmplifyV1` wake-up signing, multi-epoch R32 replay, crash/restart persistence, and passing Lean 4 proofs in `formal/lean/validator-signer-guard`.
- **Remote Custody & HA (Section 4):** End-to-end `PFSRPC1` latency benchmark on target TPM-backed confidential VM + HSM hardware validating p95 `<= 35 ms` (p99 `<= 120 ms`) up to `n = 100` including pre-warmed hit, active-height cache pinning, and cache-miss cross-AZ QC fan-out; chaos suite injecting leader kill, network partition, correlated multi-node host reboot, rogue-PCR and revoked-`raft_conf_epoch` peer rejection, dual-PCR rolling upgrade, live single-node replacement with mandatory R32 rotation on ungraceful loss, Raft-committed active-client lease failover across term changes, and planned `v2`->`v3` cutover; zero plaintext key files in release builds; verified `ExecStartPre` rejection of tampered binaries.
- **Accountability & Slashing (Section 5):** Automated suite verifying Kind 1–4 detection across height-16+ pruning windows (`T_unbond` `OR` acceptance / `AND` bond lock), zero Kind 2 false convictions across stateless lock updates, fabricated-hash Regime 2 exoneration-by-disclosure conviction, equal-view echo conflict pull, out-of-band Kind 3 walk-back without exceeding `4 MiB` commits, `<= 0.5 × (2q - n) × bond_deposit` egress-cap throttling, Regime 1 on-chain eviction/slashing and `n' < 7` alert, and Regime 2 automatic bridge/SP1/RPC `consensus_safety_halt` firing.

---

## 6. As-Built Baseline (`On main today`, Verified at `42cdd44e0`)

This section records the code implemented on `public/main` (`42cdd44e0`, 2026-12-09) and its exact delta against Sections 2–5. Line numbers and executed test commands in Section 11 remain pinned verbatim to `3e0eeaffd` (#557) so historical audit citations stay verifiable without shifting line numbers. Subsequent `public/main` merges verified by source inspection on `42cdd44e0` are:
- **`#556`, `#565`, `#567`, `#568`:** Opt-in root-key accounts, keyed-ledger record storage, and `new-devnet-accounts` ML-DSA-87 / `Committee` / `Link` profile keys.
- **`#595` (`68b38fe6a`):** `chain_tip_generation` sidecar updates on keyed-ledger commits and stale-timeout reconciliation.
- **`#596` (`999cfb821`):** Raised `VALIDATOR_SIGNER_DEFAULT_DEADLINE_MS` from 5 s to **15 s** (max 120 s via `POSTFIAT_VALIDATOR_SIGNER_DEADLINE_MS`), added atomic epoch-snapshot checks of vote, proposal, and active `Link` keys in `validator_signer.rs`, and wired `keyed_ledger::runtime::parent` into `storage_vote_guard.rs`.
- **`#613` (`6b2cf0c4f`):** Hardened zero-wait cold start and retained certified blocks when local apply fails.

### 6.1 Implementation Delta: Target Architecture vs. `On main today`

| Target Pillar | Status on `public/main` (`42cdd44e0`) | Key Gap to Close |
| --- | --- | --- |
| Sections 2.1–2.2 (Two-phase `Δ_vc`, `f + 1`-seeded relay & compact TC) | Not built (R8/R9 propose immediately; 300 s cap; prepared-voter extra timeout; R35 14-slot P2P cap) | Implement compact `PFTMOV1`, `f + 1`-seeded certificate relay, `>= 2n` topology cap, immediate TC broadcast, rotation-coupled `Δ_vc`, `q`-trimmed TC |
| Sections 2.3–2.4 (All-`n` precommit, `TimeoutAmplify`, echo, queue `Q`, V14 exit) | Not built (R13 subset precommit; R10 local timer; R11 droppable TCs; silent `tick_error`) | Implement all-`n` `prepareQC`, rate-limited `TimeoutAmplify`, event-driven echo, queue `Q`, clock heartbeat, V14 exit |
| Section 3 (`SignerGuard v3` `locked_qc` & certified-only jumps) | Not built (R23 round-only marks; R25 28,800-step cap; R18 crash dead-end) | Add `locked_qc`, same-view block match, certified-only height/view jumps, multi-epoch replay, idempotent timeout, Lean 4 |
| Sections 4.1–4.4 (Remote `PFSRPC1`, stateful-majority `2f_s + 1` Raft HA) | Not built (local `0660` Unix socket, plaintext hex keys, single `state.json`, live V1 plaintext units) | Build `PFSRPC1`, `SignerBackend`, stateful-majority `2f_s + 1` attested Raft HA, dual-PCR upgrades, separate fast-lane signer |
| Section 4.5 (Mandatory `Link` key, 3-custodian release keys, V3–V16) | Partial (`Link`/`Committee` behind `new-devnet-accounts` `#568`/`#596`; V2/V5/V3–V16 open) | Make `Link` key default, split 3 release keys immediately, add `ExecStartPre`, close V3–V16 |
| Section 5 (Kind 1–4 forensics, `T_unbond` retention, slashing/eviction) | Not built (no detection/slashing; R12 prunes below `height - 16`) | Build Kind 1–4 store exempt from R12, circuit-breakers, bond staking, Regime 1/2 slashing & eviction |

**Current runtime limits (`On main today`):** Nothing punishes equivocation; `SignerGuard::reserve` does not check block validity, QCs, or `locked_qc` (`docs/runbooks/validator-signer-move.md:138-213`); R16 covers only the seven consensus signing paths; `state.json` carries an unkeyed hash protected only by local OS file ownership; live fleet custody records (reviewed 2026-12-02) show plaintext key-file units on all six validators (V1); one person holds all three release keys (V2); default builds require ML-DSA-65 and overload the vote key (R31); and `formal/lean/validator-signer-guard` is hand-written and omits locks, cross-phase checks, restarts, and `lanes.wal`.

Abbreviations below: `node/` = `crates/node/src/`, `ordering/` = `crates/ordering_fast/src/`. "No test" means no test asserted that branch at `3e0eeaffd`. **Shared rules** (R3, R4, R14 local re-execution, R15, R49, R50 deterministic checks) activate at one height; **local rules** (R2, R6–R8, R11, R19–R29, R34–R38) apply per node on restart; **operator tools** are R39–R47. **Processes:** `transport-validator-node` runs loop and transport together (never co-run with `transport-validator-serve` on one data dir); `validator-signer-serve` answers `describe` and `sign` over a Unix socket; `rpc-serve` routes seven mempool-backed finality submissions through the loop while its heartbeat is fresh (`<= 60 s`, R48).

### 6.2 Block Loop and Round Rules (`On main today`, R1–R15, R48–R50)

| # | Rule | Enforced by | Named test |
| --- | --- | --- | --- |
| R1 | **One process, one stop.** `transport-validator-node` runs loop and transport together; fatal errors/panics stop both, while ordinary failed ticks log `tick_error` and retry indefinitely (V14; Target §2.4). | `run_transport_validator_node_cli` (`node/validator_loop.rs:3072`), `run_coordinated_loop_and_serve` (`:3175-3210`) | `coordinated_loop_early_error_stops_serve_and_returns_loop_error`, `coordinated_loop_panic_stops_serve_and_returns_panic_error` (`validator_loop_tests.rs:3398`, `:3509`) |
| R2 | **Two startup gates.** Plain key files require `--unsafe-devnet-file-signer`; non-transactional stores require `--unsafe-devnet-json-storage`; combining `--finality-signer-socket` with `--key-file` is refused. | `require_unsafe_devnet_file_signer`, `require_transactional_or_unsafe_devnet_json_storage` (`runtime_helpers.rs:157-219`) | `validator_service_requires_explicit_plaintext_file_signer_acknowledgement`, `long_running_validator_service_requires_explicit_json_storage_acknowledgement` (`transport_batch_payload_tests.rs:5987`, `:5999`) |
| R3 | **Leader rotation.** Proposer is `validators[((height mod n) + (view mod n)) mod n]` over sorted validator IDs. | `leader_for_view` (`ordering/lib.rs:355-364`) | `canonicalizes_validator_set_and_rotates_leaders` (`ordering/lib.rs:2302`) |
| R4 | **Quorum threshold.** Quorum is `floor(2n/3) + 1` (5 of 6); QCs hold `>= q` verified votes from distinct validators for one domain, round, phase, and block (or nil). | `bft_quorum_threshold` (`ordering/lib.rs:345-353`), `certify_consensus_v2_votes` (`ordering/consensus_v2.rs:663-711`) | `computes_supermajority_quorum_thresholds` (`ordering/lib.rs:2286`), `exhaustive_quorum_model_covers_n4_and_n6` (`consensus_v2/tests.rs:607`) |
| R5 | **Proposal trigger.** Leader proposes at most once per `(h, v)` when transactions wait, a heartbeat is due, or a TC mandates re-proposal. | `loop_tick` (`node/validator_loop.rs:1854-1884`), `propose` (`:2379`) | `validator_loop_six_validators_finalise_fifty_rpc_transactions_in_few_blocks` (`validator_loop_tests.rs:611`) |
| R6 | **Proposal budget.** Fresh cap: `<= 1,024` txs, `<= 2,000,000` default / `3,000,000` max bytes (first tx may exceed byte budget). Voters cap fresh escaped JSON at 3,000,000 B (exempting precommits and prepare-QC re-proposals). | `ValidatorLoopConfig::validate` (`node/validator_loop.rs:140-172`), voter check (`transport_runtime.rs:3366-3397`) | `byte_capped_mempool_batch_keeps_remaining_entries_and_chunks_by_bytes`, `voter_refuses_oversized_fresh_batch_and_exempts_precommit_and_high_qc_reproposal` (`validator_loop_tests.rs:1062`, `:3761`) |
| R7 | **Backoff on failures.** Fresh tx/byte caps divide by `2^min(max(view, failures), 16)` (floor 1); timers double up to 16 increments, capped at `max(base, --max-view-timeout-ms)`. | `effective_batch_limits`, `scaled_round_deadlines_ms` (`node/validator_loop.rs:183-216`) | `round_deadlines_scale_with_view_and_batch_limits_shrink_with_failures` (`validator_loop_tests.rs:1763`) |
| R8 | **View timeout and TC acceptance.** Timer starts at 30 s, doubles to 300 s cap (prepared voters add one extra full timeout); timeout votes use droppable queues and accepting a TC advances to `certified_view + 1` (Target §2.2–2.3). | `validator_loop_view_timeout_ms` (`node/validator_loop.rs:176-179`), `send_timeout_vote` (`:2216`), `adopt_certificate` (`:2168`) | `view_timeout_doubles_per_view_and_is_capped`, `validator_loop_skips_a_dead_proposer_on_its_own_timers` (`validator_loop_tests.rs:596`, `:870`). Extra timeout: no test |
| R9 | **TC block re-proposal.** When an accepted TC's `high_qc` names a block, the next leader must re-propose that block; a prepare QC known elsewhere need not be carried (Target §2.2). | `consensus_v2_required_reproposal` (`consensus_v2_finality.rs:129-154`), `find_reproposal_batch` (`validator_loop.rs:2291`) | `view_1_after_a_view_0_prepare_qc_must_carry_that_block`, `the_forwarded_handler_refuses_a_view_1_proposal_without_the_prepare_qc_block` (`transport_batch_payload_tests.rs:4387`, `:4987`) |
| R10 | **Empty heartbeat blocks.** From `heartbeat_block_activation_height`, after `--heartbeat-ms` (300 s default) idle, leader may propose an empty block; loop voters enforce `295 s` from local tip observation while transport-only voters skip it (Target §2.4). | `write_heartbeat_batch` (`node/validator_loop.rs:2351-2375`), `check_heartbeat_prepare_vote_allowed` (`:362-384`) | `validator_loop_idle_network_makes_heartbeat_blocks`, `voter_rejects_too_early_heartbeat_prepare_vote_and_allows_after_interval` (`validator_loop_tests.rs:770`, `:2242`) |
| R11 | **Bounded sharing.** Mempool shares chunk at 256 entries / 2,000,000 bytes (16 queued per peer); per peer, 64 timeout votes and 4 TCs buffer, dropping excess TCs and votes `> 64` views ahead. | `handle_validator_loop_line` (`node/validator_loop.rs:509-626`), `insert_verified_timeout_vote_bounded` (`:1965`) | `admit_shared_entries_skips_already_pending_tx_ids_as_already_known`, `dos_hardening_unverified_cert_fair_queue_vote_eviction_and_artifact_pruning` (`validator_loop_tests.rs:4793`, `:1931`) |
| R12 | **Height-16 artifact pruning.** Entering a height deletes timeout, round, and vote-request files below `height - 16` (orphans after 1 hour; Target §5.2 exempts `equivocation-evidence/`). | `prune_old_loop_artifacts`, `prune_old_vote_request_artifacts` (`node/validator_loop.rs:1419-1462`) | `prune_old_vote_request_artifacts_and_enter_height_keep_recent_and_inflight_files` (`validator_loop_tests.rs:3549`) |
| R13 | **Proposer flow.** Builds block, checks leadership/safety/TC re-proposal, signs proposal, collects `q` prepare votes (early-quorum default), requests precommit votes from preparing validators only (Target §2.3 broadens to all `n`), assembles commit, queues pushes, and applies locally (`#613` retains certified block on apply error). | `transport_peer_certified_batch_round` (`node/transport_runtime.rs:5562-6895`) | `validator_loop_six_validators_finalise_fifty_rpc_transactions_in_few_blocks` (`validator_loop_tests.rs:611`), `a_proposer_that_signed_and_failed_does_not_wedge_its_height` (`transport_batch_payload_tests.rs:5138`) |
| R14 | **Voter flow.** Checks sender auth, policy, 3,000,000 B cap, and heartbeat timing; on prepare, runs local batch re-execution, reserves vote lock, and signs; on precommit, reloads local block-cert vote (Target §2.3 removes this requirement) and checks `prepareQC` and safety state. | `handle_transport_block_vote_line` (`node/transport_runtime.rs:3314-3645`), `block_vote_target_with_timings` (`block_finality.rs:4526`) | `voter_rejects_too_early_heartbeat_prepare_vote_and_allows_after_interval` (`validator_loop_tests.rs:2242`), `prepare_authorization_is_persisted_before_duplicate_or_conflicting_vote` (`consensus_v2_store.rs:1044`) |
| R15 | **Lock and commit boundary.** Precommit requires a verified non-nil `prepareQC` at or above `locked_qc` (matching locked block at equal round; strictly higher round updates lock). Only a non-nil `precommitQC` commits. | `create_consensus_v2_precommit_vote` (`consensus_v2_finality.rs:274-301`), `consensus_v2_commit_from_precommit_qc` (`ordering/consensus_v2.rs:1190-1205`) | `four_nodes_require_prepare_and_precommit_qcs_for_exact_block` (`consensus_v2_finality.rs:633`), `durable_lock_rejects_conflict_and_precommit_qc_is_the_only_commit_boundary` (`consensus_v2/tests.rs:495`) |
| R48 | **`rpc-serve` beside loop.** With fresh heartbeat (`<= 60 s`), routes 7 named mempool-backed submissions through loop and waits up to 120 s (`rpc_finality_timeout` on expiry); refuses legacy finality timeout votes, proxy skips, `private_action_submit`, and `shield_batch_finality`. | `validator_loop_is_live`, `rpc_submit_via_validator_loop` (`node/validator_loop.rs:1286`, `:2796`), `private_action_rpc.rs:155` | `rpc_refuses_legacy_finality_and_proxy_skip_while_validator_loop_is_live` (`validator_loop_tests.rs:1794`), `private_action_submit_refused_while_validator_loop_is_live_but_receipt_allowed` (`private_action_rpc.rs:733`) |
| R49 | **Compact certificates.** From `compact_vote_activation_height`, certificates travel as `CompactVoteSet` (signer index, scheme tag, raw signature). Default verifier accepts ML-DSA-65 only; signer rules R23–R25 stay unchanged. | `compact_vote.rs:87-104`, `ordering/consensus_v2.rs:698-762`, `consensus_artifacts_compact.rs:195-319` | `compact_certificates_cross_activation_and_restore_from_snapshot` (`validator_loop_tests.rs:5100`) |
| R50 | **Block clock and attendance.** From `block_clock_activation_height`, replay checks monotonic nonzero block time and late votes without a local clock; live proposals cap future drift at 10 s. Attendance votes are best-effort and skip signer round records (R24). | `validate_block_clock_rules`, `own_attendance_after_apply` (`node/block_clock.rs:350-395`, `:895-938`) | `heartbeat_blocks_compose_with_block_clock_pre_and_post_activation_and_reject_tampered_clock` (`validator_loop_tests.rs:2520`) |

### 6.3 Guards, Signer, Keys, Transport, Recovery, and Upgrade (`On main today`, R16–R47)

| # | Rule | Enforced by | Named test |
| --- | --- | --- | --- |
| R16 | **Storage guard runs first.** All seven consensus signing paths call `require_unambiguous_storage_for_vote`, refusing (`storage_vote_blocked_ambiguous_local_state`) on missing/unverified store, wrong chain/parent/cache, or missing state parts (plus `keyed_ledger::runtime::parent` under `keyed-ledger` on `#596`). | `require_unambiguous_storage_for_vote` (`node/storage_vote_guard.rs:15-133`) | `ambiguous_active_transactional_state_blocks_vote_without_mutation` (`replicated_state_activation.rs:2433`), `signing_guard_refuses_one_damaged_ledger_byte_behind_warm_cache` (`block_ledger_work.rs:554`). Legacy JSON branch: no test |
| R17 | **Node persists before signing.** Proposals/votes fsync per-`(h, v, validator)` vote locks; consensus-v2 prepare/precommit/timeout persist per-height safety files under a per-height file lock before signing. | `reserve_block_proposal_vote_lock_with_sync` (`node/vote_locks.rs:158-209`), `consensus_v2_store.rs:249-322`, `:764-835` | `proposer_signature_reserves_durable_proposal_lock_before_returning` (`block_finality.rs:4893`), `prepare_authorization_is_persisted_before_duplicate_or_conflicting_vote` (`consensus_v2_store.rs:1044`) |
| R18 | **One timeout vote per round.** Signs at most one v2 timeout vote per `(h, v)` and returns saved vote on retry; crash/error between persist and save leaves round spent with no vote (Target §3.2). | `consensus_v2_timeout_vote_once` (`consensus_v2_store.rs:764-835`), `authorize_consensus_v2_timeout_vote` (`ordering/consensus_v2.rs:1020-1065`) | `consensus_v2_timeout_vote_rpc_is_finality_gated_and_durably_signed` (`rpc_serve_request_tests.rs:442`), `guard_signs_one_timeout_vote_per_round_whatever_its_phase` (`validator_signer_guard/tests.rs:658`). Saved-vote return: no test |
| R19 | **Peer UID gate.** One request per `0660` Unix socket connection; checks kernel `SO_PEERCRED` UID before reading bytes (`validator_signer_peer_refused`). | `handle_validator_signer_connection`, `unix_peer_uid` (`node/validator_signer.rs:373-396`, `:958-994`) | `signer_refuses_a_peer_uid_outside_the_allow_list_and_signs_nothing`, `signer_socket_takes_the_named_group` (`validator_signer.rs:2454`, `:1995`) |
| R20 | **Request bounds and deadlines.** Caps requests at 1 MiB, responses at 64 KiB, and concurrency at 32 (`validator_signer_busy`). Default deadline was 5 s at `3e0eeaffd`, raised to **15 s** (max 120 s) on `public/main` (`#596`). Client timeout does not cancel in-flight signing. | Constants (`node/validator_signer.rs:47-50`), `read_frame` (`:316-369`), `exchange_frame` (`:1053-1102`) | `signer_bounds_the_request_size_and_its_deadline` (`validator_signer.rs:2568`). 32-connection cap: no test |
| R21 | **Known contexts only.** Default build routes votes, transport, attendance, Task Node, FastPay, and FastSwap to vote key and proposals to proposal key (`new-devnet-accounts` `#568`/`#596` adds optional `Committee` and `Link` keys). Unlisted contexts return `validator_signer_context_refused`; private keys never leave signer. | `validator_signer_key_for_context`, `HeldKeys::describe`, `HeldKeys::answer` (`node/validator_signer.rs:121-149`, `:470-598`) | `signer_signs_only_the_finality_contexts_and_matches_the_key_file_signer`, `signer_describes_its_public_key_and_uid_and_never_returns_key_material` (`validator_signer.rs:2011`, `:1764`) |
| R22 | **Socket mode blocks key files.** `--finality-signer-socket` sets `POSTFIAT_VALIDATOR_SIGNER_SOCKET_MODE`, causing guarded readers to refuse key files (`validator_signer_file_refused_in_socket_mode`). | `enter_validator_signer_socket_mode`, `refuse_key_file_in_socket_mode` (`node/validator_signer.rs:1388-1420`) | `a_registered_data_directory_refuses_every_key_file_read` (`validator_signer.rs:1802`), `transport_envelopes_sign_through_the_registered_signer_with_no_key_file` (`validator_signer_socket_tests.rs:340`) |
| R23 | **Persist-before-sign marks.** Up to 512 `(key, chain, kind, phase)` families persist via temp-file + fsync + rename + dir-sync before signing. Rejects conflicts (`validator_signer_double_sign`) and regressions (`validator_signer_stale_round`); write errors poison record until restart (`validator_signer_state_unavailable`). Omits `locked_qc` and block equality (Target §3). | `SignerGuard::reserve`, `refuse_cross_phase_regression`, `write_state` (`node/validator_signer_guard.rs:424-454`, `:700-920`) | `guard_persists_before_signing_and_refuses_conflict_after_restart`, `guard_refuses_a_vote_below_a_round_another_phase_signed`, `a_failed_disk_sync_refuses_and_signs_nothing`, `guard_poisoned_after_a_failed_durable_write_never_authorizes_a_signature` (`validator_signer_guard/tests.rs:75`, `:592`, `:791`, `:206`) |
| R24 | **Three bypass paths.** Transport auth and Task Node proofs (`<= 1,860 s` future expiry) skip chain/round checks; attendance checks domain/form then skips round record (Target §4.5 moves off signer). | `SignerGuard::reserve` (`validator_signer_guard.rs:710-742`), `validate_tasknode_challenge` (`validator_signer.rs:66-95`) | `the_signer_signs_a_current_task_node_challenge_and_nothing_else_under_that_context` (`validator_signer_socket_tests.rs:106`). Attendance: no test |
| R25 | **28,800-step advance allowance.** Forward height+view jumps spend a 28,800-step bucket refilling at 8 steps/s (`validator_signer_advance_refused` when exceeded; Target §3.2 retires this bucket for certified-only height/view advances). | `advance_cost`, `Allowance::at`, `SignerGuard::reserve` (`validator_signer_guard.rs:129-139`, `:790-837`) | `one_far_future_request_is_refused_and_the_allowance_refills` (`validator_signer_guard/tests.rs:716`) |
| R26 | **Domain and floor binding.** `--initialize-state` binds keys, chain ID, genesis hash, and optional `--min-height` once; restarts verify keys/domain and only allow raising `--min-height`. | `SignerGuard::open`, `read_state` (`node/validator_signer_guard.rs:389-594`) | `guard_is_bound_to_its_initialized_domain_and_checks_it_on_open`, `initialization_floor_refuses_earlier_rounds_of_its_domain_across_restart` (`validator_signer_guard/tests.rs:502`, `:427`) |
| R27 | **Directory permissions and lock.** Record dir (`state.json`, `lanes.wal`, `lock`, `lowered.journal`) requires owner-only mode and safe ancestors; second signer fails `validator_signer_state_locked`; `lanes.wal` v2 is unreadable by older binaries. | `owned_private`, `checked_directory`, `take_lock` (`node/validator_signer_guard.rs:319-386`) | `guard_refuses_symlink_and_world_readable_state`, `guard_refuses_writable_ancestors_and_valid_json_checksum_tampering` (`validator_signer_guard/tests.rs:227`, `:242`) |
| R28 | **Startup signer verification.** Retries unreachable signer up to 60 s, checks record health, registered vote/proposal keys (plus active profile `Link` key atomically on `#596`), and `highest_signed_height` within 64 heights of node records. | `register_validator_signer_socket`, `refuse_validator_signer_behind` (`node/validator_signer.rs:1600-1678`) | `rpc_serve_refuses_a_signer_whose_key_is_not_the_validators`, `readiness_reports_a_signer_that_holds_another_key` (`validator_signer_socket_tests.rs:491`, `:447`). 64-height check: no test |
| R29 | **Mark export, import, and lowering.** `consensus-signer-export` exports committed height and highest rounds (not full history); `--import-*` raises marks after fencing; stopped `validator-signer-lower-marks` lowers marks above `--to-height` (`>= committed + 1`) and journals to `lowered.journal`. | `consensus_signer_export` (`validator_signer.rs:1521-1571`), `import_consensus_marks`, `lower_validator_signer_marks` (`validator_signer_guard.rs:618-698`, `:950-1074`) | `imported_consensus_marks_refuse_the_recorded_round_and_allow_the_next`, `lowering_marks_is_journaled_and_needs_the_signer_stopped` (`validator_signer_guard/tests.rs:885`, `:962`) |
| R30 | **Plaintext key file.** `validator_keys.json` stores plaintext hex (ML-DSA-65 default); Unix readers require `0600`; `validator-keys` refuses registry edits at tip > 0 (V8 umask window). | `validate_validator_key_file`, `write_validator_key_file` (`storage_commit.rs:243`, `:1695-1700`), `validate_private_file_permissions` (`consensus_artifacts.rs:5044-5059`) | `init_writes_private_key_files_owner_only` (`governance_history_manifest_tests.rs:3096`), `private_material_reads_reject_group_readable_files` (`consensus_history.rs:1115`) |
| R31 | **Vote-key overloading (default build).** Default builds sign transport, Task Node, FastPay, and FastSwap with vote key; `new-devnet-accounts` (`#568`/`#596`) adds `Link`/`Committee` keys (Target §4.5 makes mandatory). | `validator_signer_key_for_context` (`validator_signer.rs:121-149`), `sign_transport_envelope_auth` (`transport_protocol.rs:56`) | `signer_signs_only_the_finality_contexts_and_matches_the_key_file_signer` (`validator_signer.rs:2011`) |
| R32 | **Registry-driven rotation.** Update committed at height `R` activates at `R + 1`; FastPay/bridge membership checked separately; signer records bind one key set so new keys need a fresh record at `--min-height`. | `create_validator_registry_update` (`governance.rs:961`), `SignerGuard::open` (`validator_signer_guard.rs:551-556`) | `superseded_registry_rotation_history_continues_to_next_certified_height` (`validator_registry_continuation_tests.rs:141`) |
| R33 | **Custody reporting.** `private_readiness` reports `none`, `plaintext_key_file` (`validator_signer_unsafe_file`), or `socket` (requiring distinct UID, registered keys including `#596` `Link` key, healthy record, and no data-dir key file). | `custody_reasons` (`node/private_readiness_read.rs:538-571`) | `private_readiness_custody_refuses_a_local_read_a_file_signer_and_a_shared_key`, `private_readiness_socket_signer_needs_another_user_and_no_key_file` (`private_readiness_read_tests.rs:571`, `:723`) |
| R34 | **Per-connection caps (PR #492).** Max 256 connections: 240 topology (`<= 32` per validator/address), 16 non-topology (`<= 4`/address); up to 32 refused sockets linger 1 s; idle closes at `min(10 s, --timeout-ms)`. | `transport_address_limits`, accept loop (`node/transport_runtime.rs:1235-1274`, `:1800-1823`) | `connection_over_the_open_cap_gets_a_rejection_line`, `transport_limits_topology_capacity` (`transport_runtime_tests.rs:1342`, `:731`). 32-lingering cap: no test |
| R35 | **Per-request concurrency caps.** Max 16 concurrent requests (14 topology, 2 non-topology, `<= 1` per non-topology address); idle connections hold no slot; close after 4,096 requests. | Permit pools, slot acquisition (`node/transport_runtime.rs:1129-1133`, `:2103-2186`) | `idle_open_connections_leave_request_slots_free`, `more_requests_at_once_than_slots_are_all_answered` (`transport_runtime_tests.rs:1128`, `:1643`). 4,096 cap: no test |
| R36 | **Per-frame size and deadlines.** Single JSON line `<= 4 MiB`; read/write deadlines `<= min(10 s, --timeout-ms)` with 1 s write-progress checks. | `read_transport_line_from`, `write_transport_frame_io` (`transport_protocol.rs:674-812`) | `one_deadline_bounds_the_whole_read_of_a_request`, `one_deadline_bounds_the_whole_write_of_an_answer` (`transport_runtime_tests.rs:1747`, `:2180`). > 4 MiB frame: no test |
| R37 | **Auth and bind guard.** Requests require a registry-validator signature (ML-DSA-65 default; profile `Link` key under `new-devnet-accounts`). Listener binds loopback, private, or link-local hosts only. | `validate_transport_envelope_auth`, `validate_controlled_transport_bind_host` (`transport_protocol.rs:143-197`, `:2344-2379`) | `plaintext_transport_bind_guard_allows_only_private_hosts_by_default` (`transport_batch_payload_tests.rs:5949`). Forged envelope: no test |
| R38 | **Hard ceilings.** No flag raises connection, slot, frame, or deadline ceilings; `--max-connections` (default 100,000/pass) and `--timeout-ms` (default 30,000) only tighten them. | `run_transport_validator_node_cli` (`validator_loop.rs:3092-3099`), `transport_validator_serve_inner` (`transport_runtime.rs:1071-1203`) | `refused_connections_do_not_end_a_pass_early` (`transport_runtime_tests.rs:1576`) |
| R39 | **Startup reconciliation.** Runs R2 gates, R28 signer checks, pending ordered-commit journal recovery, tip-sidecar sync (`#595` `chain_tip_generation`, `#613` zero-wait cold start), and schedules catch-up (R40). | `run_transport_validator_node_cli` (`validator_loop.rs:3072-3171`), `recover_ordered_commit_journal` (`storage_commit.rs:2946`) | `status_recovers_pending_ordered_commit_journal` (`consensus_history.rs:4763`), `stale_tip_sidecar_is_reconciled_on_startup_and_post_round_tip_read` (`validator_loop_tests.rs:3308`) |
| R40 | **Automatic pull catch-up.** Pulls and verifies missed certified blocks on startup or missing-parent signal; logs snapshot-recovery notice when 0 blocks apply and `> f` peers report next block pruned. | `ValidatorCatchUpWorker::start`, `validator_pull_catch_up_pass` (`validator_catch_up.rs:1007-1361`) | `a_validator_back_after_a_long_absence_pulls_what_it_missed_and_votes_again`, `a_validator_whose_missing_blocks_were_pruned_everywhere_is_told_to_restore` (`quorum_delivery_six_validator_tests.rs:708`, `:1425`) |
| R41 | **Signed snapshot restore.** `snapshot-import-signed` requires a non-existent destination, verifies publisher signatures, and omits keys and signer records (checkpoint snapshots omit consensus-v2 safety files; fence old validator per V7). | `import_signed_snapshot`, `verify_signed_snapshot_manifest` (`node/batch_snapshot.rs:1875-2019`, `:3894`) | `signed_snapshot_roundtrip_rejects_tampering_and_preserves_signer_isolation`, `snapshot_import_rejects_nonempty_destination_before_any_mutation` (`snapshot_deployment.rs:1649`, `:1893`) |
| R42 | **Threshold release manifest.** `postfiat.release_manifest.v3` requires `>= 2` of `>= 3` ML-DSA-65 signatures from pinned keyset, valid window, order (R43), and chain identity; `--check` skips download unless local binary supplied. | `verify_release_manifest_v3`, `validate_release_keyset_v1` (`node/release_upgrade.rs:1053-1147`) | `a_manifest_built_from_the_artifacts_and_signed_by_two_is_a_release` (`release_upgrade.rs:4634`) |
| R43 | **Strict release ordering.** `installed-release.json` rejects downgrades (`release_downgrade`) and conflicting release IDs at equal sequence (`release_sequence_conflict`) with no override flag. | `execute_upgrade` (`node/release_upgrade.rs:2330-2370`) | `an_older_release_is_refused_and_the_same_release_is_up_to_date` (`release_upgrade.rs:4243`) |
| R44 | **Manual journaled upgrade.** Locks, journals, stops units, backs up state, atomically renames binary, restarts units, checks health (never signer binary revision, V4), and rolls back on failure or interruption. Exit codes: 0 done, 2 args, 3 security, 4 preflight, 5 rolled back, 6 rollback failed, 10 available, 11 activation near. | `execute_upgrade`, `recover_interrupted_upgrade`, `rollback_and_verify` (`node/release_upgrade.rs:2138-3040`) | `an_interrupted_upgrade_is_rolled_back_before_anything_else`, `an_upgrade_is_not_complete_until_its_sequence_is_on_disk`, `check_reports_and_refusals` (`release_upgrade.rs:4407`, `:4092`, `:4309`) |
| R45 | **Backup exclusions and key scan.** Excludes safety/QC dirs, vote/owned locks, Ethereum/FastSwap signing dirs, `runtime`, `readiness`, and root `validator_keys.json`—omits `external-lane-checkpoint-signing` (V15) and scans only files `<= 1 MiB` (V16). Refuses overlapping signer-guard paths. | `DEFAULT_BACKUP_EXCLUDES`, `key_bearing_files`, `verify_signer_guard_isolation` (`release_upgrade.rs:58-79`, `:671-701`, `:1354`) | `the_backup_holds_no_key_and_no_vote_record_and_keeps_owner_and_mode`, `signing_records_and_key_files_under_any_name_are_never_backed_up_or_rolled_back` (`release_upgrade.rs:3769`, `:3889`) |
| R46 | **Release keyset rotation.** Requires threshold signatures from current keyset, matching prior ID, and distinct new ID; retains old keyset beside new one. | `verify_release_keyset_rotation`, `apply_release_keyset_rotation` (`release_upgrade.rs:755-845`) | `a_keyset_rotation_needs_two_signers_of_the_keyset_it_replaces` (`release_upgrade.rs:4551`) |
| R47 | **Pre-start binary verification gap.** `release-manifest-verify` runs only on the two read-replica units in `ops/validator-rpc/`; static `systemd/` units run no check and generated units check a separate deployment manifest (V5). | `verify_installed_release` (`release_upgrade.rs:851-885`), `batch_snapshot.rs:2444-2714` | `the_pre_start_check_ties_the_running_binary_to_a_signed_manifest` (`release_upgrade.rs:4733`), `two_user_stage_writes_a_signer_unit_and_an_rpc_unit_without_key_files` (`signer_two_user_units.rs:128`) |

### 6.4 Worked Math (`On main today`, Verified at `3e0eeaffd`)

- **View timeout (`validator_loop.rs:176-200`, base 30 s, cap 300 s):** views 0..4+ -> `30 s, 60 s, 120 s, 240 s, 300 s`; round/vote deadlines -> `15/20 s, 30/40 s, 60/80 s, 120/160 s, 240/300 s`.
- **Quorum and proposer (`ordering/lib.rs:345-364`):** `q = floor(2n / 3) + 1`, `f = floor((n - 1) / 3)`, minimum intersection `2q - n > f`:

| Validators `n` | 1 | 4 | 6 | 7 | 16 | 25 | 100 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Fault tolerance `f` | 0 | 1 | 1 | 2 | 5 | 8 | 33 |
| Quorum `q` | 1 | 3 | 5 | 5 | 11 | 17 | 67 |
| Quorum intersection `2q - n` | 1 | 2 | 4 | 3 | 6 | 9 | 34 |

  With `validator-0`..`validator-5`: height 10 views 0..2 -> `validator-4`, `validator-5`, `validator-0`; height 7 view 3 -> `(1 + 3) mod 6 = 4` (`validator-4`).
- **Proposal backoff (`validator_loop.rs:204-216`):** views/failures 0, 1, 3, 10 -> `1,024 / 2,000,000 B`, `512 / 1,000,000 B`, `128 / 250,000 B`, `1 / 1,953 B`.
- **Heartbeat floor (`validator_loop.rs:220-223`):** `300,000 - min(30,000, 5,000) = 295,000 ms` (4 min 55 s).
- **Signer allowance (`validator_signer_guard.rs:37-38`, rate 8 steps/s, cap 28,800):** Prepare at `(5, 0)` spends 5 (28,795 left); Precommit at `(5, 0)` spends 0; jump to `(28800, 0)` spends 28,795 (0 left); `(28801, 0)` refused; after 3,600 s restart, `(57600, 0)` spends 28,800 and succeeds.
- **Transport limits (`transport_runtime.rs:1800-1823`):** 6 validators distinct addresses -> `32` conns / `2` slots per address; all 6 behind one address -> `192 / 14`; 100 distinct -> `2 / 1`; non-topology -> `4 / 1`.
- **Upgrade disk (`release_upgrade.rs:2449-2452`):** `2 × data_dir + binary + 536,870,912`. For `10 GiB` data + `100 MiB` binary: `21,474,836,480 + 104,857,600 + 536,870,912 = 22,116,564,992 bytes` (`~20.6 GiB`).

---

## 7. Operator Playbook, Live Fleet Records, and Open Findings (`On main today`)

### 7.1 Current Failure Playbook (`On main today`)

| Situation | Code behavior | Operator action |
| --- | --- | --- |
| Plain key file / mode not `0600` | Refused without `--unsafe-devnet-file-signer` (R2) or `chmod 0600` (R30) | Run isolated signer; enforce `0600` owned by signer user. |
| Unverified or legacy JSON store | Refused without `--unsafe-devnet-json-storage` (R2) | Migrate and verify transactional store before production runs. |
| Signer unreachable / wrong key / `> 64` behind | Retries 60 s then exits; `key_mismatch` / `state_behind` (R28) | Start signer first; verify registered key; confirm no duplicate signer before mark import (R29). |
| `double_sign` / `stale_round` / `advance_refused` | Refuses signature (R23, R25) | Keep record; audit caller; for `> 28,800` jump stop signer and restart once with `--min-height H+2` or import marks. |
| Far-ahead mark / `state_unavailable` | Blocks rounds (R29); write error poisons signer until restart (R23) | Verify no legitimate votes before `validator-signer-lower-marks`; fix disk I/O before restart. |
| `storage_vote_blocked_ambiguous_local_state` | Blocks all 7 consensus paths (R16) | Inspect error detail, verify store, or restore signed snapshot. |
| Validator behind / pruned peers | Auto-pulls blocks (R40); logs snapshot notice if pruned | Fence old validator, restore snapshot into new dir, preserve signing history above tip (V7). |
| `postfiat-node upgrade` / journal left | Defaults mismatch examples; skips signer revision (V3, V4); recovers journal first (R44, V13) | Pass `--binary-path`, `--service-units` (with signer), `--signer-guard-dir`, `--catch-up-source`; never delete journal manually. |
| Moving or rotating a key | Record binds one key set (R29, R32) | Fence old signer and import marks/lanes for moves; init fresh record at `R + 1` for rotations. |
| Connection refused / `tick_error` / `rpc_finality_timeout` | Rejects over cap (R34); `tick_error` retries silently (V14); 120 s RPC wait (R48) | Check `TasksMax=4096`; alert on `validator-loop/events.jsonl`; query tx receipt on timeout. |

### 7.2 Recorded Live Fleet State

Sourced from repository records (custody last reviewed 2026-12-02; release/height read 2026-12-03, reported 2026-12-04); no live host was queried.

| Item | Recorded state | Record date | Source |
| --- | --- | --- | --- |
| Chain & consensus | `postfiat-wan-devnet-2` (6 validators, genesis `ce22ca8c…3e90a9`), Consensus v2, quorum 5/6, ML-DSA-65 | 2026-12-02 | `docs/status/network-status.md:12-34` |
| Running release | All 6 on `train-a-r10` (`e1bdf889e`) at height 2,264 (`network-status.md` lags at `train-a-r9`) | Read 2026-12-03, reported 12-04 | `2026-12-04___claude__orchard_fixes...md:8`, `:22` |
| Signer custody & loop | All 6 recorded on plaintext key-file units (12-02; un-rechecked 12-03, V1); loop status unrecorded | Custody 2026-12-02; loop 12-04 | `network-status.md:229-240`; `2026-12-04___dravlic...md:218` |
| Heartbeats, transport (#492), compact votes (#547) | Heartbeats/clock inactive; #492 and #547 merged 2026-12-05 with no live install recorded | 2026-12-02 / 12-05 | `master-state.md:70-75`; `ed1ec35fb`, `26e68ab6f` |
| Keyed state engine | Standalone crate merged (#554); wired behind `keyed-ledger` feature (`#565`, `#595`, `#596`) | 2026-12-09 | `crates/state_engine/README.md`, `crates/node/src/keyed_ledger.rs` |
| `upgrade`, release keys & public RPCs | `upgrade` qualified on replicas/testnets only; one person holds all 3 release keys (V2); two public read servers stuck at 2,259 on 12-04 | 2026-12-02 / 12-04 | `master-state.md:53-56`; `release-process.md:55-59`; `dravlic` handoff `:129-133` |

### 7.3 Open Findings (`On main today`, V1–V16) and New-Devnet Migration

**Severity:** **High** = single fault exposes/loses key or record, enables double-sign, or runs an unsigned binary; **Medium** = needs second fault, race, or non-example setup; **Low** = hygiene or bounded limit without key/safety loss.

| # | Finding | Where | Severity | Closure Path |
| --- | --- | --- | --- | --- |
| V1 | Recorded live fleet runs plaintext key-file units instead of isolated signer | `validator-signer-move.md:7-11`; `network-status.md:229-240` | High | Immediate: deploy built socket signer (§1.4); Mainnet: §4.1–4.3 |
| V2 | One person holds all three release keys; code cannot verify human separation | `docs/release-process.md:55-59`; `release_upgrade.rs:1053-1113` | High | Immediate: split keys across 3 custodians (§1.4, §4.5) |
| V3 | `upgrade` defaults mismatch static `systemd/` example paths and unit names | `release_upgrade.rs:32-36`; `systemd/*.example:20` | Medium | Section 4.5 |
| V4 | Default `upgrade` unit list skips signer restart and never checks signer revision | `release_upgrade.rs:35-36`, `:2789-2795` | Medium | Section 4.5 |
| V5 | Static `systemd/` units run no `ExecStartPre` release check (generated units check deployment manifest) | `systemd/postfiat-validator-node.service.example:20`; `batch_snapshot.rs:2444-2462` | Medium | Section 4.5 |
| V6 | `upgrade --check --rotate-keyset FILE` mutates keyset before reading `--check` | `cli_dispatch.rs:947-963`, `:995` | Medium | Section 4.5 (no test) |
| V7 | Snapshot restore does not establish full signing history above restored tip | `batch_snapshot.rs:3657-3677`, `:4003-4016` | Medium | Section 4.3–4.4 |
| V8 | `validator-keys` writes temp file with default umask before setting `0600` after rename | `storage_commit.rs:1695-1700`; `storage/src/lib.rs:2902-2911` | Medium | Section 4.5 |
| V9 | Release, keyset-rotation, and uptime signing commands skip `0600` checks | `cli_dispatch_parts/group_05.rs:3545`, `:3591`, `:3817` | Low | Section 4.5 |
| V10 | Handler rejections read fresh status (possible full ledger decode on cache miss) | `transport_protocol.rs:888-905`; `transport_runtime.rs:1953-1998` | Low | Section 4.5 |
| V11 | Emergency rotation runbook stages keys into node data dir; `validator-key-stage` allows it on signer hosts | `validator-emergency-key-rotation.md:82-89`; `lifecycle_queries.rs:999-1024` | Medium | Section 4.5, O7 |
| V12 | Static `systemd/` example units disagree on signer unit name | `systemd/postfiat-validator-*.service.example` | Low | Section 4.5 |
| V13 | Failed `record_pending` rename vs. failed dir-sync yield divergent recovery states | `release_upgrade.rs:2833-2955` | Low | Section 4.5 (no test) |
| V14 | Repeated `tick_error` failures keep loop running silently with fresh heartbeat | `validator_loop.rs:1734-1737`; `transport_runtime.rs:2280-2328` | Low (liveness risk at `n=6`) | Section 2.4 |
| V15 | `DEFAULT_BACKUP_EXCLUDES` omits `external-lane-checkpoint-signing` | `release_upgrade.rs:58-71`; `external_lane_checkpoint_source.rs:45` | Medium | Section 4.5 (no test) |
| V16 | Backup key scanner inspects only regular files `<= 1 MiB` for four quoted field names | `release_upgrade.rs:72-79`, `:671-701` | Low | Section 4.5 |

**New-devnet migration status (`public/main` `42cdd44e0`):** The port to a new genesis with corrected supply, the [keyed state engine](ledger-state-by-key-v1.md), [compact votes](consensus-compact-vote-v1.md), and [root-key accounts](signatures-multischeme-v1.md) retains FastPay, FastSwap, private payments, bridges, vaults, order book, NFTs, and NAVCoins. On `42cdd44e0`: ML-DSA-87 vote keys, `Link`/`Committee` keys, and root accounts exist behind `new-devnet-accounts` (`#556`, `#567`, `#568`, `#596`); keyed storage exists behind `keyed-ledger` (`#565`, `#595`, `#596`, `#613`); compact votes are built (`#547`); governance-enforced scheme verification, removing `active_validator_ids` numbered synthesis, and private payments beside the loop (`O10`) remain to be wired.

---

## 8. Formal Verification (`formal/lean/validator-signer-guard`)

- **Proven today (`superstructure/manifests`, hand-written model of `SignerGuard::reserve`):** `guard_no_double_sign_reachable`, `guard_no_double_sign`, `guardReachable_mark_mono`, `guardStep_mark_mono`, `guard_rejects_regression`, `guard_rejects_below_min_height`, `guard_rejects_wrong_domain`, `guard_rejects_when_poisoned`, `guard_allowed_preserves_valid_and_bounds_advance`, and `allowance_at_bounded`.
- **Omitted today:** bypass paths (R24), cross-phase round tying (`guard_idempotent_same_message` does not carry over verbatim to Rust), same-view block equality, cross-view `locked_qc` / `safeNode`, crash/restart persistence, mark import/lowering, and `lanes.wal`.
- **Target extensions (Section 3.3):** Extend `formal/lean/consensus-v2` and `formal/lean/validator-signer-guard` to cover single-`high_qc` view changes, post-GST view-synchronization overlap, `Proposal < Prepare < Precommit < Timeout` ordering, same-view block equality, cross-view `locked_qc` / `safeNode`, crash/restart persistence, certified-only height/view advances (including `TimeoutAmplify` and multi-epoch replay), and idempotent timeout re-signing.

---

## 9. Differences Between `validator-rpc-profiles-v1.md` and Code (`3e0eeaffd`)

| [`validator-rpc-profiles-v1.md`](validator-rpc-profiles-v1.md) | Code at `3e0eeaffd` |
| --- | --- |
| Packaged units verify binary against installed manifest before start (§3.2 step 7) | Only read-replica units run `release-manifest-verify`; `systemd/` examples run none, generated units check deployment manifest (R47, V5) |
| Health gate runs `rpc-probe` requiring `ok: true` (§3.2 step 8) | Gate calls `status` and `private_readiness`; passes without custody evidence if neither probe reports socket mode (R44, V4) |
| `--check` downloads and verifies candidate binary (§3.2 step 1) | `--check` fetches channel manifest and skips download; `--rotate-keyset` runs before `--check` (R42, V6) |
| Keyset file must be `0644` owned by root (§2.2) | Mode and owner are not checked (`release_upgrade.rs:2249`) |
| Signatures require distinct keyset signer with matching public key (§2.4 rule 2) | Also checks pinned algorithm and publisher (`release_upgrade.rs:1255-1258`) |
| Read-path p95 `<= 250 ms` and `99.9%` availability (§6) | Targets only; unenforced in code |

---

## 10. Open Engineering Items (O1–O10)

| # | Item | Target Section |
| --- | --- | --- |
| O1 | Run root two-user test (`rpc_serve_under_another_user_signs_through_the_group_socket`) on a configured Linux host. | QA |
| O2 | Add missing tests for R18 saved-timeout return, R16 JSON branch, R8 extra timeout, R20 32-conn cap, R24 attendance, R28 64-height check, R34–R37 edge cases, V6, V13, and V15. | §2, §4.5 |
| O3 | Deploy isolated socket signer immediately (§1.4) and remote hardware HA signer before mainnet (§4). | §1.4, §4 |
| O4 | Implement certified-only height/view advance in `SignerGuard v3` (issue `#383`). | §3.2 |
| O5 | Refresh `network-status.md` to `train-a-r10` (height 2,264), recheck custody, and commit roll recipe. | Ops |
| O6 | Confirm whether live six validators run `transport-validator-node` block loop. | Ops |
| O7 | Add signer steps to `docs/runbooks/validator-emergency-key-rotation.md` and guard `validator-key-stage` (V11). | §4.5 |
| O8 | Complete remaining Section 7.3 new-devnet wiring (unconditional ML-DSA-87, governance scheme check, drop numbered committee synthesis). | §4.5, §7.3 |
| O9 | Route Ethereum and external-lane checkpoint votes into the decoupled fast-lane/checkpoint `Committee` signer (§4.1) and wire Kind 4 fast-lane slashing (§5.1–5.2). | §4.1, §5.1 |
| O10 | Resolve `private_action_submit` through `rpc-serve` while the block loop is active (R48). | Loop/RPC |

---

## 11. Verification Commands (`On main today`)

Binary tests live in `node/validator_loop_tests.rs`, `node/transport_runtime_tests.rs`, `node/private_action_rpc.rs`, and `crates/node/src/main_parts/tests/`; process suites live in `crates/node/tests/validator_signer_process.rs` and `validator_signer_two_user_units_process.rs`. Doc and manifest checks run on this branch. Rust test commands below passed on `public/main` at `3e0eeaffd` (except `check-superstructure --strict`, which exits 1 while any box has open gaps, and the root two-user test, verified via `--list`).

```bash
# Spec branch: manifest checker, doc links, redaction check, secret scan
scripts/check-superstructure
scripts/check-superstructure --strict
python3 scripts/test-check-superstructure.py
scripts/public-doc-links
scripts/docs-site-redaction-check
scripts/public-secret-scan
python3 scripts/test-public-doc-links scripts/public-doc-links
python3 scripts/test-public-secret-scan scripts/public-secret-scan

# public/main at 3e0eeaffd: library and binary suites
cargo test --locked -p postfiat-ordering-fast --lib -- computes_supermajority_quorum_thresholds canonicalizes_validator_set_and_rotates_leaders exhaustive_quorum_model_covers_n4_and_n6 durable_lock_rejects_conflict_and_precommit_qc_is_the_only_commit_boundary
cargo test --locked -p postfiat-node --lib -- guard_ lowering_marks imported_consensus_marks one_far_future_request a_failed_disk_sync initialization_floor a_missing_lane_record open_removes_temporaries decoder_
cargo test --locked -p postfiat-node --lib -- signer_ a_registered_data_directory_refuses_every_key_file_read readiness_separates
cargo test --locked -p postfiat-node --lib -- prepare_authorization proposer_signature_reserves proposer_durable_lock four_nodes_require ambiguous_active signing_guard_refuses
cargo test --locked -p postfiat-node --lib -- init_writes_private_key_files_owner_only private_material_reads private_readiness_custody private_readiness_socket superseded_registry_rotation fastpay_signer_committee_rotation_dry_run two_user_stage_writes_a_signer_unit
cargo test --locked -p postfiat-node --lib -- status_recovers_pending_ordered_commit_journal signed_snapshot_roundtrip snapshot_import_rejects_nonempty
cargo test --locked -p postfiat-node --lib -- a_manifest_built an_older_release an_interrupted_upgrade a_second_upgrade an_upgrade_is_not_complete the_backup_holds signing_records_and_key_files_under_any_name check_reports_and_refusals a_keyset_rotation the_pre_start_check
cargo test --locked -p postfiat-node --bin postfiat-node -- validator_loop view_timeout_doubles coordinated_loop voter_ idle_chain_without_heartbeat dos_hardening byte_capped round_deadlines_scale signer_registration_stays stale_tip_sidecar prune_old_vote_request admit_shared_entries rpc_refuses_legacy_finality
cargo test --locked -p postfiat-node --bin postfiat-node -- connection_over_the_open_cap connection_past_the_open_cap idle_connection_closes transport_limits_topology_capacity idle_open_connections more_requests_at_once pass_end_does_not_wait one_deadline_bounds a_request_that_stops refused_connections_do_not_end
cargo test --locked -p postfiat-node --bin postfiat-node -- validator_service_requires long_running_validator_service rpc_serve_refuses_the_signer_socket_together_with_a_key_file plaintext_transport_bind_guard a_proposer_that_signed a_forwarded_proposal view_1_after_a_view_0 the_forwarded_handler_refuses consensus_v2_timeout_vote_rpc_is a_validator_back_after two_validators_off a_validator_whose_missing

# Ignored suites
cargo test --release --locked -p postfiat-node --bin postfiat-node validator_loop::tests -- --include-ignored --test-threads=1 --nocapture
cargo test --locked -p postfiat-node --bin postfiat-node validator_signer_socket_tests -- --ignored
cargo test --locked -p postfiat-node --test validator_signer_two_user_units_process two_user_units_start_the_signer_rpc_and_transport_without_a_data_dir_key -- --ignored --exact
cargo test --release --locked -p postfiat-node --bin postfiat-node ten_thousand_requests_return_every_slot -- --ignored

# Root two-user integration test (CI skips; requires numeric OS IDs)
sudo POSTFIAT_TWO_USER_SIGNER="${SIGNER_UID:?}:${SERVING_UID:?}:${SHARED_GID:?}" \
  cargo test --locked -p postfiat-node --test validator_signer_process \
  rpc_serve_under_another_user_signs_through_the_group_socket -- --ignored --exact
```

---

## 12. History

| Date | Change | Reference |
| --- | --- | --- |
| 2026-11-28 | `postfiat-node upgrade`, signed release manifest, and release ordering ship in `v0.5.0-devnet2`. | `docs/status/master-state.md:53-56` |
| 2026-12-05 | Transport limits (#492), standalone state engine (#554), and compact votes (#547) merge; founder freezes old chain for new devnet. | `ed1ec35fb`, `f69d2a8cb`, `26e68ab6f` |
| 2026-12-06 | First through third v1 revisions on PR #564 address 47, 35, and 28 fact-check findings pinned to `3e0eeaffd`. | PR #564, `038d94ac0` |
| 2026-12-09 | Added v2 Target Architecture covering compact `PFTMOV1` / single-`high_qc` view changes, unified relay-tree dissemination, deterministic rotation-coupled `Δ_vc` and rate-limited `TimeoutAmplify`, validator-indexed pending queue `Q`, `SignerGuard v3` (`Proposal < Prepare < Precommit < Timeout`, certified-only height/view jumps, `TimeoutAmplify` and multi-epoch replay, cross-view `locked_qc`), stateful-majority `2f_s + 1` attested Raft HA with dual-PCR upgrades and decoupled fast-lane signer, mandatory `Link` key separation, immediate V1/V2 mitigations, and self-contained Kind 1–4 accountable safety; reconciled `On main today` through `public/main` (`42cdd44e0`, `#556`–`#613`). | Branch `docs/validator-service-v2-conformance` |
