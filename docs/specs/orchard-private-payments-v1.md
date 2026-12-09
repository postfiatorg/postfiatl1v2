# Orchard private payments: proposed v2 specification and shipped v1.1 reference

> **Status boundary.** This document contains two distinct parts.
> - **Proposed mainnet target architecture (`asset-orchard-v2`, pending founder ruling — not built):** Sections [V2-1 through V2-6](#proposed-asset-orchard-v2-target-architecture-pending-founder-ruling) specify the proposed Option A mainnet design addressing 7 underlying defects (recorded as 5 critical / P0 and 10 high / P1 findings across four automated academic conformance checks against ZIP 224, ZIP 226, Halo IACR 2019/1021, and Zerocash IACR 2014/349). Nothing in `asset-orchard-v2` is built or adopted until the founder rules on [Decisions D1–D6](#founder-decision-brief-proposed-v2). Final gate equations and byte-level binary wire tables will be frozen in companion implementation specs prior to external audit.
> - **Shipped devnet-2 implementation (`asset-orchard-v1`, on `public/main` today):** Implemented on `public/main` at pinned commit `cd480946c5ea48a96d1ca20aafbcfe77341dc210` (verified unchanged in `crates/privacy_orchard` through `42cdd44e0`). Devnet-2 activated deposit binding (H) at block 2263 and sound circuits (S) at block 2264, with **0 of 3 required external security reviews passed** (spec fact-check, independent Rust code review, and Halo2 constraint-soundness audit) and no recorded live deposit, swap, or private withdrawal under H and S. Its complete specification appears in the [Shipped `asset-orchard-v1` Reference](#shipped-asset-orchard-v1-devnet-2-reference-on-main-today) and is proposed for withdrawal-only sunset under Decision D1.

## Plain-English glossary

| Term | Plain-English meaning |
| --- | --- |
| Note | A private coin record holding one asset type, a positive whole-number amount, an owner address, and random blinding values. Only its commitment hash and encrypted copy appear on-chain. |
| Anchor | A saved Merkle-tree root of the pool's note list from an earlier block. Spenders prove their note belonged to that list without saying which note it was. |
| Nullifier | A unique one-use serial number published when a note is spent. Spending the same note twice reproduces the same serial number, which validators reject. |
| H and S | Devnet-2 upgrade heights on `asset-orchard-v1`. H requires new deposits to match their public burn amount and adds policy checks to disclosed exits. S turns on repaired `v1` circuits. |
| Split-note action | A uniform shielded slot (from ZIP 224 and ZIP 226) pairing one input and one output. A split input references an existing pool note to prove an asset is genuine without spending it, letting wallets break notes into payment and change outputs or combine notes privately. |
| Homomorphic value commitment and binding signature | A locked curve commitment (`cv^net`) to each action's hidden net amount for one asset. Validators add these commitments across actions and verify one joint signature to confirm zero inflation per asset without seeing amounts. |
| Clean-slate pool isolation | Launching a repaired privacy protocol in a new pool starting from zero notes, while locking the older pool to withdrawals only across a public balance counter (turnstile). Historical bugs in an older pool cannot drain deposits in the new pool. |
| Non-custodial swap construction (PCZT) | A Partially Constructed Shielded Transaction workflow where each trade party keeps its spending keys and private note records on its own machine, proves its own side of the trade, checks the quoted price, and joins signatures without trusting a shared builder. |
| Halo2 circuit soundness audit | An independent cryptographic review checking every equation, lookup table, and wiring constraint inside a zero-knowledge circuit to confirm no attacker can forge notes. |
| Quantum-recoverable note plaintext | A structured note format (ZIP 2005) that derives note randomness from a saved seed inside the encrypted note. If elliptic-curve math weakens against quantum computers, holders can prove ownership and move funds privately into a post-quantum pool. |
| Batch verification | Checking many zero-knowledge proofs together in one randomized validator check instead of one by one. |
| Viewing keys (`ivk`, `fvk`, `ovk`) | Read-only keys derived from a wallet's spending key. An incoming viewing key (`ivk`) sees received notes; a full viewing key (`fvk`) and outgoing viewing key (`ovk`) let auditors inspect both incoming and outgoing transfers without spending authority. |
| Diversifier (`d`) | An 11-byte random tag that lets one wallet generate many unlinkable receiving addresses (`g_d`, `pk_d`) from a single key. |
| DAP | Decentralized Anonymous Payment—the Zerocash academic model for private payments that hide sender, recipient, and amount while proving no coins are created from thin air. |
| Faerie Gold attack | A spend-blocking attack where a sender tricks two distinct output notes into sharing the same uniqueness input (`rho`), causing their future spend tags to collide. |
| NAVCoin, reserve packet, band, and FX fix | A NAVCoin tracks governed net asset value against a settlement asset. A reserve packet supplies the epoch price, a band caps allowed drift in basis points, and an FX fix binds a negotiated quote and fill limit. |
| B23 facility | A governed NAVCoin issuance and redemption facility with a named spread recipient in its v2 policy. Private redemption is blocked so the public path books the spread credit. |
| PQ pool | A separate post-quantum shielded ledger with isolated keys and balances. |

## Conformance remediation map (7 root defects; 5 P0 and 10 P1 findings)

Automated conformance checks of `v1.1` against the four literature benchmarks pinned in `superstructure/orchard/component.toml` (ZIP 224, ZIP 226, Halo IACR 2019/1021, and Zerocash IACR 2014/349) reported **5 critical (P0)** and **10 high (P1)** findings across those four reports. (These automated literature checks diagnose design gaps; they are separate from the **3 required external human security reviews**—spec fact-check, independent code review, and constraint-soundness audit—of which `0 of 3` have passed.) Grouping overlapping findings by underlying defect yields **7 distinct root defects** summing exactly to **5 P0 + 10 P1**:

| Root defect | Per-paper findings (5 P0 + 10 P1 exact) | `v1.1` behavior on `public/main` | Proposed `v2` rule |
| --- | --- | --- | --- |
| 1. In-place soundness upgrades without pool isolation | 1 P0 (ZIP 224) | Devnet-2 activated H and S in place, leaving un-audited pre-H/pre-S notes spendable against post-repair deposits | [V2-1](#v2-1-clean-slate-pool-isolation-turnstile-bounds-and-pause-controls) |
| 2. Whole-note-only swaps without Split Notes or homomorphic value balance | 1 P0 (ZIP 226) · 2 P1 (ZIP 224, Zerocash) | Two bespoke `k = 15` circuits forbid splitting/merging notes, leak exact denominations, and omit homomorphic `cv^net` | [V2-2](#v2-2-unified-split-note-action-circuit-issuance-and-governed-pricing) |
| 3. Custodial shared swap builder & spent-commitment leaks | 1 P0 (Zerocash) · 2 P1 (ZIP 224, ZIP 226) | Shared builder ingests both spend keys into one process and publishes spent note commitments in unconstrained public swap records ([R18](#rule-r18)) | [V2-2](#v2-2-unified-split-note-action-circuit-issuance-and-governed-pricing), [V2-3](#v2-3-non-custodial-two-bundle-pczt-swaps-and-leak-removal) |
| 4. Primary-action future-nullifier & swap-record linkability | 3 P1 (ZIP 224, ZIP 226, Zerocash) | Private-primary NAVCoin actions ([R24](#rule-r24)) reuse the spend circuit on a singleton tree, publishing the new note's future spend tag at creation (and ZIP 224 flags R18+R24 linkage together) | [V2-2](#v2-2-unified-split-note-action-circuit-issuance-and-governed-pricing), [V2-3](#v2-3-non-custodial-two-bundle-pczt-swaps-and-leak-removal) |
| 5. Un-audited custom circuits, vendored Halo2 fork & legacy verifying keys | 1 P0 (Halo) · 1 P1 (Halo) | `0 of 3` external security reviews passed on custom `k = 15` circuits and a 361-line Halo2 fork; legacy unsound verifying keys and frozen `v3`/`v1` labels remain in consensus | [V2-1](#v2-1-clean-slate-pool-isolation-turnstile-bounds-and-pause-controls), [V2-2](#v2-2-unified-split-note-action-circuit-issuance-and-governed-pricing), [V2-4](#v2-4-canonical-binary-framing-csprng-batch-verification-and-dos-budgets), [V2-6](#v2-6-hard-mainnet-launch-gates-formal-proofs-audits-and-tests) |
| 6. No formal DAP security proof | 1 P0 (Zerocash) | No formal security definitions or reduction proofs; the Lean model covers only a separate cleartext debug pool | [V2-6](#v2-6-hard-mainnet-launch-gates-formal-proofs-audits-and-tests) |
| 7. Malleable JSON batch IDs & unamortized `SingleVerifier` | 2 P1 (ZIP 226, Halo) | Batch IDs hash literal embedded JSON strings (with JS `2^53 - 1` vs. Rust `2^64 - 1` bounds); consensus runs `SingleVerifier` per proof without batch amortization | [V2-1](#v2-1-clean-slate-pool-isolation-turnstile-bounds-and-pause-controls), [V2-4](#v2-4-canonical-binary-framing-csprng-batch-verification-and-dos-budgets) |

*(Additional medium-severity privacy and operational items closed in `v2`: disclosed withdrawals publishing viewing keys ([R23](#rule-r23)), missing ZIP 32/316 Unified Viewing Keys and `ovk`, missing ZIP 2005 quantum-recoverable note plaintexts, unpruned root history, and coarse all-or-nothing pause flags.)*

## Founder Decision Brief (Proposed v2)

All six decisions below are **pending founder ruling** and **not implemented on `public/main`**. Each compares the recommended mainnet target (Option A) against a concrete intermediate path (Option B). Technical details live once in [V2-1 through V2-6](#proposed-asset-orchard-v2-target-architecture-pending-founder-ruling), which specifies Option A; if the founder selects any Option B, the corresponding V2 subsection will be scoped down before implementation begins.

### D1. Clean-slate `asset-orchard-v2` pool isolation and turnstile controls ([V2-1](#v2-1-clean-slate-pool-isolation-turnstile-bounds-and-pause-controls))

- **On main today:** On devnet-2, H and S activated in place inside `asset-orchard-v1`, leaving un-audited pre-H/pre-S notes spendable against post-repair deposits. (A fresh mainnet genesis starts empty by construction, so clean-slate isolation governs both devnet-2 sunset and barring future in-place circuit upgrades.) Commitment-root history never prunes, and the pool pause is a single all-or-nothing switch.
- **Option A (Recommended):** Freeze `v1` to withdrawal-only on devnet-2, launch clean-slate `v2` at zero notes with zero legacy verifying keys or allowlists, cap amounts at `2^63 - 1`, bound active anchors to `N = 512` finalized blocks, and add four granular pause flags (including in-circuit custom-asset pausing). **Engineering effort:** 4–6 eng-weeks (basis: ~1 wk state schema split, ~1–2 wks signed turnstile & BigInt gateway codec, ~1 wk `N = 512` ring buffer + pause switches, ~1–2 wks wallet migration UX).
- **Option B (Intermediate):** Launch clean-slate `v2` at zero notes with the `2^63 - 1` cap and `N = 512` anchor bound, while deferring granular per-mode pause switches to a post-launch governance upgrade. **Engineering effort:** 3–4 eng-weeks.
- **Trade-offs:** Option A requires devnet-2 holders to withdraw and re-deposit across a public turnstile (with staggered exit UX to avoid amount linkage) and adds 1–2 eng-weeks for pause wiring. Option B saves 1–2 eng-weeks but leaves governance without exit-only incident pausing at launch.

### D2. Unified ZIP 224/226 Action circuit, bootstrap issuance, and companion pricing ([V2-2](#v2-2-unified-split-note-action-circuit-issuance-and-governed-pricing))

- **On main today:** Two bespoke `k = 15` circuits (Swap v5 and One-note v3) handle whole notes only, attach unconstrained public swap accounting records ([R18](#rule-r18)) that leak spent commitments, and reuse the spend circuit on private-primary NAVCoin mints ([R24](#rule-r24)), publishing each new note's future spend tag at creation.
- **Option A (Recommended):** Adopt a uniform Action circuit adapting upstream `zcash/orchard` + ZIP 226 (witnessed `AssetBase`, Merkle-enforced `split_flag` Split Notes, algebraic `DeriveNullifier` mod `p_P`), a ZIP 227-style Bootstrap Transparent Issuance Output solely for the first genesis note of each custom asset (with subsequent deposits and primary mints executed via private shielded Actions), a separate lightweight `PricingCheck` proof (`k = 10/11`) cryptographically bound to Party A's bundle, and unmodified upstream `halo2_proofs` (dropping the 361-line fork). **Engineering effort:** 22–30 eng-weeks (basis: ~10–14 wks adapting ZSA gadgets + `enable_flags` + `NoteCommit^{OrchardZSA}`, ~4–5 wks `PricingCheck` + bootstrap issuance, ~8–11 wks node/wallet/prover rewrite; requires a full independent circuit audit because personalization, pricing, and issuance differ from upstream Zcash).
- **Option B (Intermediate — Non-ZIP-226 scoped privacy repair):** Retain separate swap and egress circuits for an early delegated-prover deployment, strip spent commitments from public swap records ([R18](#rule-r18)), replace the private-primary spend proof ([R24](#rule-r24)) with a dedicated output-commitment circuit, and add a standalone 1-to-2 split/merge circuit without variable-base `cv^net` or binding signatures. **Engineering effort:** 10–14 eng-weeks (basis: ~6–8 wks output + split circuits, ~4–6 wks node/wallet updates).
- **Trade-offs:** Option A carries roughly double the initial build effort, but delivers full ZIP 224/226 conformance, odd-lot transfers, non-custodial binding signatures, and a cleaner two-circuit audit boundary. Option B saves 12–16 eng-weeks (~8–12 calendar weeks with 2–3 engineers) and closes the R18/R24 privacy leaks, but leaves three bespoke circuits to audit and **does not achieve ZIP 226 conformance** or native two-bundle binding signatures.

### D3. Non-custodial two-bundle PCZT swaps and removing disclosed withdrawals ([V2-3](#v2-3-non-custodial-two-bundle-pczt-swaps-and-leak-removal))

- **On main today:** A single shared process ingests both counterparties' complete wallet notes and signs for both inputs. Disclosed withdrawals ([R23](#rule-r23)) remain accepted whenever the global egress registry is inactive, publishing viewing-key components (`ak`, `nk`, `rivk`) on-chain.
- **Option A (Recommended):** Replace the shared builder with a five-role, two-bundle PCZT swap protocol (each counterparty proves its own Action bundle locally and runs a 2-round commit-reveal RedPallas binding signature without sharing spend keys, note openings, or blinding scalars) and remove disclosed withdrawals ([R23](#rule-r23)) from `v2` genesis (while disabling R23 on `v1` at a new future governance height `R23_DISABLE_HEIGHT`). **Engineering effort:** 6–8 eng-weeks (depends on D2 Option A; basis: ~2–3 wks PCZT binary wire & commit-reveal signing protocol, ~3–4 wks CLI/browser/gateway state machine, ~1 wk R23 removal & tests).
- **Option B (Intermediate):** Disable disclosed withdrawals ([R23](#rule-r23)) at `R23_DISABLE_HEIGHT` / `v2` genesis and split signing from proving on the existing swap flow so each party holds its spend key locally (or in an HSM) and signs only after verifying quoted terms, while an explicit delegated prover or enclave builds the joint witness. **Engineering effort:** 4–6 eng-weeks (basis: ~2–3 wks detached signing flow, ~2–3 wks delegated prover + R23 removal).
- **Trade-offs:** Option A eliminates both spend-key custody and note-opening delegation, but introduces interactive two-round commit-reveal signing, Round-1 abort handling, and Round-2 last-mover broadcast optionality (mitigated via short quote expiries), and depends on D2 Option A. Option B removes spend-key custody without waiting for unified Action circuits, but the delegated prover still observes both parties' note openings and trade sizes.

### D4. Canonical binary BLAKE2b-256 IDs, upstream Halo2, and CSPRNG batch verification ([V2-4](#v2-4-canonical-binary-framing-csprng-batch-verification-and-dos-budgets))

- **On main today:** Batch IDs hash literal embedded JSON strings (`swap_json`, `output_validity_action_json`), allowing relays to alter whitespace or key order and produce distinct batch IDs for the same signed swap. Validators run `SingleVerifier` per proof atop a 361-line Halo2 fork with a 1 MiB proof cap, no `O(1)` mempool pre-check ordering, and no per-block CPU budget.
- **Option A (Recommended):** Replace embedded JSON strings with canonical fixed-width binary encoding and ZIP 244/246-style `BLAKE2b-256` structured tree-hashed digests, drop the 361-line Halo2 fork in favor of unmodified upstream `halo2_proofs`, verify block bundles via per-validator CSPRNG `BatchVerifier` (one `BatchVerifier` per circuit size `k`, fail-fast block rejection on consensus failure, `O(1)`-first mempool admission), and enforce strict per-bundle and per-block caps. **Engineering effort:** 5–7 eng-weeks (basis: ~2–3 wks Rust/JS/Python binary codecs & test vectors, ~2 wks upstream `halo2_proofs` startup VK derivation + `BatchVerifier`, ~1–2 wks mempool pre-checks & hardware benchmarks).
- **Option B (Intermediate):** Keep external JSON RPC payloads temporarily for gateway compatibility, but parse actions into typed structs before computing canonical binary `BLAKE2b-256` batch IDs/sighashes, and enable CSPRNG `BatchVerifier` with block caps. **Engineering effort:** 4–5 eng-weeks (saves ~1–2 wks of external gateway transport changes).
- **Trade-offs:** Option A requires coordinated SDK/gateway upgrades, but removes dual-codec maintenance and ends cross-language malleability cleanly. Option B trims short-term gateway churn by 1–2 eng-weeks while maintaining two encoders until a later cutover.

### D5. ZIP 2005 quantum recoverability and ZIP 32/316 institutional keys ([V2-5](#v2-5-quantum-recoverability-institutional-keys-and-recipient-checks))

- **On main today:** Post-quantum migration ([R40](#rule-r40)) requires exiting unspent Orchard notes through a public account. Deposit wallets ([R29](#rule-r29)) use ad-hoc per-note random seeds with raw hex keys and no viewing-key hierarchy or outgoing viewing keys (`ovk`).
- **Option A (Recommended):** Lock ZIP 2005 quantum-recoverable note plaintexts (carrying 11-byte diversifier `d`, 32-byte `asset_base`, lead byte `0x03`, and mandatory recipient-side seed and `epk` verification) into `v2` from genesis, and ship hardened-only ZIP 32 HD keys, Bech32m spending keys, Bech32m ZIP 316 Unified Payment Addresses and Unified Viewing Keys, and `fvk`-derived `ovk` outgoing decryption. **Engineering effort:** 5–7 eng-weeks (basis: ~2–3 wks plaintext format, `DiversifyHash`, recipient checks, ~3–4 wks ZIP 32/316 Bech32m keys & `ovk` decryption).
- **Option B (Intermediate):** Lock ZIP 2005 recoverable note plaintext format (including `d[11]` and `asset_base[32]`) and recipient verification into `v2` at genesis (because note encoding cannot be changed retroactively for minted notes), and deliver ZIP 32/316 Unified Viewing Keys and `ovk` in a follow-on wallet release. **Engineering effort:** 3–4 eng-weeks.
- **Trade-offs:** Option A adds structured backup UX and 2–3 eng-weeks up front, but delivers institutional HSM compatibility and read-only `ovk`/`fvk` compliance auditing at launch. Option B preserves irreversible genesis-day quantum recoverability while deferring custody-UX tooling.

### D6. Mainnet assurance gates and phased TVL ramp ([V2-6](#v2-6-hard-mainnet-launch-gates-formal-proofs-audits-and-tests))

- **On main today:** `0 of 3` required independent reviews have passed, no formal DAP security reduction exists, four state-level regression tests are missing (duplicate-nullifier replay across all paths [R15](#rule-r15), duplicate previously recorded output [R16](#rule-r16), active-proposer refusal [R37](#rule-r37), and Solana exit accounting on private-primary transitions [R38](#rule-r38)), and no live transaction is recorded under H and S. Launching mainnet with live capital before passing formal DAP proofs and `3 of 3` independent reviews is **rejected as non-viable** and is not offered as an option.
- **Option A (Recommended — Uncapped mainnet immediately after full assurance gate):** Require all four gates before any live mainnet capital: (1) published formal DAP security reductions (`L-IND`, `TR-NM`, and an in-pool-counterfeiting-resistant `BAL` covering Action + Bootstrap Issuance + `PricingCheck` + 2-round commit-reveal binding signature) and Halo2 parameter review; (2) `3 of 3` independent reviews (spec fact-check, dual-firm external audit of Rust/upstream-Halo2 integration and Halo2 constraint soundness across both circuits, plus remediation re-audit); (3) closure of the four regression gaps and measured hardware benchmarks; and (4) live multi-validator `v2` testnet runs covering plain P2P transfers, deposits, PCZT swaps, primary actions, and withdrawals. Once all gates pass, open mainnet without artificial per-asset TVL ceilings. **Calendar duration:** **18–22 gross calendar weeks** (basis: 6–8 calendar weeks for a dedicated cryptographer/formal-methods team drafting composite formal proofs and arithmetization alongside final wallet build with 4–6 weeks overlap, plus 12–14 calendar weeks for dual-firm external audit, findings triage, and remediation re-check = **12–16 net calendar weeks** after code freeze).
- **Option B (Intermediate — Full assurance gate plus consensus-enforced 90-day TVL caps):** Enforce the **exact same mandatory formal proof and `3 of 3` independent audit bar** before any live capital (zero waiver of formal DAP proofs), plus add a consensus-enforced governance parameter `max_live_total` per registered asset (checked alongside per-asset turnstile accounting on every deposit and primary mint, e.g., `$1,000,000` equivalent per asset) during an initial 90-day live operational burn-in before governance lifts caps to uncapped mainnet. **Calendar duration:** **18–22 gross calendar weeks** (**12–16 net calendar weeks** post-freeze, `< 1 eng-week` for consensus `max_live_total` checks), followed by a 90-day capped burn-in.
- **Trade-offs:** Both Option A and Option B incur full external dual-firm audit cost (typically $250k–$500k) before live funds enter the pool. Option A avoids 90 days of artificial liquidity caps that can block large institutional NAVCoin ticket sizes (such as multi-million-dollar subscriptions), whereas Option B trades 90 days of ticket-size capacity for hard on-chain blast-radius limits during live operational ramp-up.

### Principal risks of the recommended Option A path

1. **Schedule duration:** Option A requires an estimated **42–58 eng-weeks** of implementation (~20–28 calendar weeks assuming 2–3 engineers working in parallel across independent workstreams) plus **12–16 net calendar weeks** of post-freeze external audits and formal proof finalization, totaling **32–44 calendar weeks** end-to-end.
2. **Custom circuit and multiparty-Schnorr audit scope:** Even though `asset-orchard-v2` adapts upstream `zcash/orchard` / ZIP 226 gadgets and drops the Halo2 fork, adding governance-scoped personalization, Bootstrap Issuance, `PricingCheck`, and the 2-round commit-reveal RedPallas binding signature requires a **full independent cryptographic audit** (explicitly covering concurrent-session and nonce-reuse defenses in the 2-round signature).
3. **Interactive swap liveness, last-mover optionality, and throughput ceiling:** Two-round PCZT swaps allow Round-1 aborts and give Party B a Round-2 last-mover broadcast option after receiving `(R_A, s_A)` (mitigated by tight 10–30 second quote/FX reservation expiries and desk-level abort accountability). At `<= 16` proofs per 2-second block and 3 proofs per swap, chain-wide swap throughput is bounded to **5 swaps per block (~2.5 swaps/sec)** until hardware benchmarks justify higher caps or `PricingCheck` folding in a later upgrade.
4. **Unmeasured v2 hardware timings and anchor-window calibration:** Target circuit sizes (`k = 12/13` Action, `k = 10/11` `PricingCheck`), `<= 150 ms` `BatchVerifier` budgets, and `N = 512` finalized blocks (~17 minutes at 2 s finality) are engineering targets awaiting hardware benchmarks. Institutional desks with multi-hour compliance approvals must complete compliance screening on the quote *before* locking the PCZT anchor.

### Reconciled decision and effort summary

Engineering effort (1 FTE eng-weeks) and calendar duration (assuming 2–3 engineers in parallel plus post-freeze audit/proof critical path) are reported in separate rows so units are never mixed:

| Decision | Option A | Option B | Primary trade-off |
| --- | --- | --- | --- |
| D1. Clean-slate v2 pool & turnstile | 4–6 eng-weeks | 3–4 eng-weeks | Migration UX vs. removing historical solvency risk |
| D2. Unified Action, Issuance & PricingCheck | 22–30 eng-weeks | 10–14 eng-weeks | Higher build effort vs. full ZIP 226 conformance & 2-circuit scope |
| D3. Two-bundle PCZT swap & no R23 | 6–8 eng-weeks | 4–6 eng-weeks | Commit-reveal abort/optionality UX vs. zero spend-key/opening custody |
| D4. Binary BLAKE2b IDs, upstream Halo2 & batch | 5–7 eng-weeks | 4–5 eng-weeks | Coordinated SDK cutover vs. ending malleability & Halo2 fork |
| D5. ZIP 2005 PQ recovery & ZIP 32/316 + `ovk` | 5–7 eng-weeks | 3–4 eng-weeks | Structured backups vs. private PQ recovery & auditor `ovk`/`fvk` |
| **Build effort subtotal (D1–D5)** | **42–58 eng-weeks** | **24–33 eng-weeks** | **Parallel build (2–3 eng): 20–28 cal-wks (A) / 12–16 cal-wks (B)** |
| **D6. Formal proofs & dual-firm audits** | **12–16 net cal-wks** | **10–14 net cal-wks** | **Opt. A: 18–22 gross wks; Opt. B omits 2-round Schnorr audit (~2 wks less) & adds 90-day TVL cap** |
| **Total calendar timeline to launch** | **32–44 cal-weeks** | **22–30 cal-weeks** | **Opt. B adds 90-day consensus `max_live_total` cap; neither waives formal proofs** |

---

## Proposed `asset-orchard-v2` target architecture (pending founder ruling)

This section specifies the proposed `asset-orchard-v2` protocol under **Option A** across Decisions D1–D6. Every rule labeled `V2-*` is **pending founder ruling and not yet implemented on `public/main`**. It preserves Post Fiat's justified institutional controls—governance-registered canonical asset IDs (R1), governed NAV/FX pricing bands (R14), per-asset turnstile accounting (R20), withdrawal disclosure policies (R22), bridge-supply reconciliation (R38), issued-asset eligibility gates (R39), PQ pool separation (R40), and B23 public redemption routing (R41)—while aligning its shielded cryptography with ZIP 224, ZIP 226, ZIP 227, Halo (IACR 2019/1021), and Zerocash (IACR 2014/349).

**Field notation used in V2-2 and V2-3:**
- `p_P` denotes the Pallas base field modulus (equal to the Vesta scalar field modulus, i.e., the native Halo2 circuit field `F_{p_P}`).
- `q_P` denotes the Pallas scalar field modulus (used for Pallas elliptic-curve scalar multiplications, value-commitment blinding scalars `rcv`, and RedPallas signatures).

### V2-1. Clean-slate pool isolation, turnstile bounds, and pause controls

1. **Clean-slate domain, native asset definition, and empty genesis.** `asset-orchard-v2` uses `pool_id = "asset-orchard-v2"` and `note_version = 2` inside R2's `pool_domain`. Within `asset-orchard-v2`, **native `PFT`** (Post Fiat's native fee/gas token) is the native shielded asset (`is_native_asset = 1`, `AssetBase = V^Orchard`). Every other governance-registered issued asset (`pfUSDC`, NAVCoins, registered institutional assets) is a **custom asset** (`is_native_asset = 0`, `AssetBase ≠ V^Orchard`). Mainnet genesis initializes `asset-orchard-v2` with zero notes, zero nullifiers, and an empty depth-32 commitment tree.
2. **Withdrawal-only sunset of `asset-orchard-v1` and stripping of legacy keys.** On chains with prior `v1` history (devnet-2), governance disables new deposits and swaps in `asset-orchard-v1`, leaving it withdrawal-only across its transparent turnstile. Mainnet `v2` consensus binaries strip all `v1` pre-S verifying keys (Swap v3/v4, One-note v1/v2), strip R26 devnet-2 allowlists, and remove R14's chain-agnostic height-608 divisor branch.
3. **Signed 64-bit value cap and registry-enforced transparent flows (ZIP 209 / ZIP 226).** Every note amount, deposit, withdrawal, and transparent asset balance is bounded to `MAX_VALUE = 2^63 - 1` (`9,223,372,036,854,775,807`). Per-asset turnstile state enforces `live_total = ingress_total - egress_total >= 0` in checked 128-bit arithmetic (and enforces `live_total <= max_live_total` per asset if D6 Option B's 90-day governance TVL cap is selected).
   - **Registry-derived transparent flows:** On the wire, transparent per-asset flow vectors MUST carry canonical governance-registered `asset_id` strings (never raw prover-supplied `AssetBase` curve points). Consensus rejects unknown, zero-value (`value_balance_a = 0`), out-of-range (`|value_balance_a| > 2^63 - 1`), or duplicate `asset_id` entries, and deterministically computes `AssetBase_a = V^Orchard` (for native `PFT`) or `AssetBase_a = PallasHashToCurve("postfiat.asset_orchard.v2.asset_base", tag.lo || tag.hi)` (for custom assets), rejecting any custom-asset hash in `{O_P, V^Orchard, R^Orchard, K^Orchard, L^Orchard, SpendAuthG}`.
   - **Fail-closed direction matrix for BOTH native `PFT` and custom assets:**
     - `value_balance_a < 0` (shielding value into the pool, for BOTH native `PFT` and custom assets): forbidden on standalone P2P transfers, swaps, and withdrawals; permitted ONLY when matched atomically to a verified public burn (R19/R39) or governed R24 primary-route mint (and for custom assets, ONLY after the asset has been bootstrapped into the tree).
     - `value_balance_a > 0` (unshielding value out of the pool): for custom assets, permitted ONLY on validated `v2` private withdrawals (R22/R39) or governed R24 primary-route spends (R38/R39/R41); for native `PFT`, permitted for validated withdrawals and Action-proportional shielded transaction fees (explicitly debiting `PFT`'s `live_total` and incrementing `egress_total_PFT` under R20 so fees can never bypass the turnstile).
   - **Cross-language integer transport:** JavaScript gateways transport amounts above `Number.MAX_SAFE_INTEGER` (`2^53 - 1`) as canonical decimal strings or BigInt values mapped to binary `u64`.
4. **Bounded rolling anchor window (`N = 512` finalized blocks).** Active consensus state retains a ring buffer of post-block commitment-tree roots from the latest `N = 512` **distinct finalized blocks** (~16 KiB active state); archive nodes retain full checkpoints independently. At 2-second target finality, `N = 512` blocks yields ~17 minutes of anchor validity. Institutional desks requiring multi-hour compliance approvals MUST screen quotes prior to locking the PCZT anchor.
5. **Granular pause controls (ZIP 226 `enableZSA` alignment).** Governance provides four orthogonal switches: `orchard_pool_paused` (global halt), `enable_orchard_spends`, `enable_orchard_outputs`, and `enable_custom_assets`. Setting `enable_orchard_outputs = false` with `enable_orchard_spends = true` activates exit-only recovery mode. All three mode flags are bound in-circuit inside every Action proof via `enable_flags = enable_orchard_spends + 2*enable_orchard_outputs + 4*enable_custom_assets`.
6. **Multi-pool wallet migration policy (ZIP 315 spirit).** Once `asset-orchard-v2` activates, reference wallets block new `v1` deposits, display explicit turnstile privacy warnings on every transparent crossing, and guide users through uniform-denomination staggered withdrawals from `v1` across distinct blocks before re-depositing into `v2`.

### V2-2. Unified Split-Note Action circuit, issuance, and governed pricing

`asset-orchard-v2` composes three clean mechanisms: (1) a **Uniform ZIP 224 / ZIP 226 Action Circuit** for all private transfers, splits, merges, native `PFT` deposits, post-bootstrap custom-asset deposits, private withdrawals, primary spends/mints, and swap legs; (2) a **ZIP 227-Style Bootstrap Transparent Issuance Output** restricted strictly to inserting the initial genesis note of a custom asset into an empty pool; and (3) a **Companion `PricingCheck` Circuit** cryptographically bound to Party A's bundle for governed NAV/FX swaps.

#### Tier 1: Uniform ZIP 224 / ZIP 226 Action circuit

1. **Witnessed `AssetBase ∈ P*` and ZIP 226 `NoteCommit^{OrchardZSA}` layout (no in-circuit hash-to-curve).** Consensus derives `AssetBase` off-circuit from governance-registered `asset_id` strings. Inside the Action circuit, `AssetBase` is witnessed as an auxiliary non-identity Pallas point (`AssetBase ≠ O_P`) with private Boolean `is_native_asset ∈ {0, 1}` (`is_native_asset = 1 => AssetBase = V^Orchard`; `is_native_asset = 0 => AssetBase ≠ V^Orchard`). Every `v2` note commitment uses the exact 6-field ZIP 226 Sinsemilla message layout—`(g_d[256], pk_d[256], value[64], rho[255], psi[255], AssetBase[256])` (1,342 bits + 8 zero padding bits = 135 ten-bit Sinsemilla words)—unconditionally for all `v2` notes:

```text
cm = NoteCommit^{OrchardZSA}_{rcm}(g_d, pk_d, value, rho, psi, AssetBase)
```

with `cmx = Extract_P(cm)`. The Action circuit, its Sinsemilla personalization tag (`postfiat.orchard.v2.note_commit`), and its compiled VerifyingKey remain **chain-agnostic** so the exact audited testnet VerifyingKey promotes unchanged to mainnet; cross-chain and cross-genesis replay protection (`chain_id`, `genesis_hash`, `pool_id`) is enforced strictly via the canonical `BLAKE2b-256` transaction sighash (V2-4.1) and consensus-derived domain tags.

2. **Exact ZIP 226 Split-Note constraints (`split_flag ∈ {0, 1}`) and unconditional spend-authority checks.** Each Action pairs one input slot and one output slot sharing `AssetBase`, governed by private Boolean `split_flag`:
   - `split_flag = 1 => is_native_asset = 0` (split inputs apply only to custom assets).
   - `v^old` remains the real copied note's value inside `NoteCommit^{OrchardZSA}` and Merkle verification.
   - Effective value-commitment input `v' = (1 - split_flag) * v^old` (`v' = v^old` on ordinary spends; `v' = 0` on split inputs).
   - **Mandatory Merkle path on ALL Custom-Asset Actions, including Split Inputs:**

```text
(v^old = 0 ∧ is_native_asset = 1) ∨ (Valid depth-32 Orchard-MerkleCRH path from cmx^old to anchor)
```

   Only native `PFT` dummy notes (`v^old = 0`, `is_native_asset = 1`, `split_flag = 0`) bypass Merkle membership, preventing rogue-`AssetBase` linear-combination counterfeiting.
   - **How zero-balance receivers build a Split Input (and light-client witness batching):** Because a `split_flag = 1` input may copy *any* previously committed note of that `AssetBase` in the commitment tree (including the asset's public genesis bootstrap note), a zero-balance receiver proves Merkle membership of that bootstrap note, sets `v' = 0`, and bypasses `pk_d` ownership. Full nodes expose a batch frontier endpoint returning genesis bootstrap openings and current Merkle paths for *all* governance-registered assets in one response so light wallets avoid leaking asset-specific intent to RPCs.
   - **Unconditional `rk` spend authority (ZIP 224 §4.17.4):** Across **every** Action (real spends, native dummy spends, and `split_flag = 1` inputs), the circuit unconditionally enforces `ak ≠ O_P` with canonical sign bit (`sign(ak) = 0`), `g_d ≠ O_P`, and `rk = ak + [alpha]SpendAuthG` (verified by consensus against a RedPallas SpendAuthSig). Ownership `ivk = CommitIvk(Extract_P(ak), nk, rivk) ≠ 0` and `pk_d = [ivk]g_d` are enforced whenever `split_flag = 0` and `v^old > 0`, and bypassed on `split_flag = 1` or native dummy inputs (for which wallets sample fresh ephemeral `(ask, ak, nk)` rather than reusing real spend keys).

3. **In-circuit variable-base Pedersen value commitment and all three pause constraints (ZIP 226).** Each Action constrains `v^old, v^new ∈ [0, 2^63 - 1]` and enforces all three public pause switches in-circuit:
   - `enable_orchard_spends = 0 => v' = 0` (constraining `v'`, not `v^old`, so Custom-Asset Split Inputs remain well-defined);
   - `enable_orchard_outputs = 0 => v^new = 0`;
   - `enable_custom_assets = 0 => is_native_asset = 1`;
   and computes:

```text
cv^net = [v' - v^new]AssetBase + [rcv]R^Orchard
```

4. **Exact ZIP 224 / ZIP 226 algebraic `DeriveNullifier` (`mod p_P`) and mandatory nullifier uniqueness.** Replacing `v1.1`'s Poseidon R4, `asset-orchard-v2` adopts Orchard's elliptic-curve nullifier construction over the native Pallas base field `F_{p_P}`:

```text
split_flag = 0:  nf^old = Extract_P([(PRF^{nfOrchard}_{nk}(rho^old) + psi^old) mod p_P] K^Orchard + cm^old)
split_flag = 1:  nf^old = Extract_P([(PRF^{nfOrchard}_{nk}(rho^old) + psi^nf)  mod p_P] K^Orchard + cm^old + L^Orchard)
```

where `L^Orchard = GroupHash^P("z.cash:Orchard", "L")` and `psi^nf = ToBase^{Orchard}(PRF^{expand}_{split_nf_seed}([0x0A] || rho^old))` using BLAKE2b-512 `PRF^{expand}` over 32 fresh CSPRNG bytes `split_nf_seed`. **Mandatory consensus uniqueness:** Every Action's `nf^old`—including native dummy spends and `split_flag = 1` inputs—MUST be checked for uniqueness against the transaction and global nullifier set and inserted into the consensus nullifier set. Every Action enforces `rho^new = nf^old`, preventing Faerie Gold collisions across all shielded Action outputs.

5. **Normative Action public instance, parametric blinding, and generation ID.** The Action circuit derives its zero-knowledge blinding row count parametrically from `ConstraintSystem::blinding_factors()` (matching Halo2 IPA requirements for its finalized column queries), binds active generation ID `asset_orchard.action.v2.0` inside the transcript domain, and exposes 8 chain-agnostic Pallas base-field public instance elements per Action: `(anchor, cv^net.x, cv^net.y, nf^old, rk.x, rk.y, cmx^new, enable_flags)`. Consensus verifies `enable_flags` against the including block's active governance pause state. Target circuit size is `k = 12` or `k = 13` (max gate degree 5, 10-bit Sinsemilla lookups); exact gate equations and row allocations will be published in a standalone formal arithmetization document and benchmarked before audit.

6. **Homomorphic Binding Signature, plain P2P transfers, and native/post-bootstrap deposits.** For any single-party bundle of `m` Actions (`2 <= m <= 12`; wallets MUST pad 1-Action transactions to at least `2` Actions with a dummy or split input for arity hiding) with registry-verified transparent flows `[(asset_id_a, value_balance_a)]`, consensus computes:

```text
bvk = sum_{i=1..m}(cv^net_i) - sum_{a}([value_balance_a]AssetBase_a)
```

and verifies a RedPallas Binding Signature under `bvk` over the canonical `BLAKE2b-256` sighash:
   - **Plain shielded-to-shielded P2P transfers:** Single bundle (`>= 2` Actions), paying Action-proportional fees via `value_balance_PFT > 0` in native `PFT` (ZIP 317 style) with zero custom-asset transparent flows.
   - **Native `PFT` deposits:** Single bundle with a native dummy input (`v^old = 0`, `is_native_asset = 1`, `split_flag = 0`, bypassing Merkle membership), `value_balance_PFT = -deposit_amount < 0`, and a signed public `PFT` burn—keeping `(d, g_d, pk_d, rcm, psi)` completely private on-chain.
   - **Post-bootstrap custom-asset deposits & R24 primary mints:** Once at least one note of a custom asset exists in the tree, all subsequent public deposits (R19/R39) and R24 private-primary mints execute via a standard Action (`split_flag = 1` copying an existing note of that `AssetBase`, paired with `value_balance_a = -amount < 0` matched atomically to the signed public burn or governed R24 primary route)—keeping `(d, g_d, pk_d, rcm, psi)` private on-chain and eliminating R24's second proof and future-nullifier leak.

#### Bootstrap Transparent Issuance Output (first genesis note of a custom asset only)

When zero notes of a newly registered custom asset exist in the empty `v2` tree, no `split_flag = 1` Merkle witness exists yet. That custom asset's **initial genesis note** enters via a ZIP 227-style **Bootstrap Transparent Issuance Output** (permitted ONLY when the asset has zero prior committed notes in `asset-orchard-v2`):

1. **Public validation and consensus-derived `rho_issuance`.** Consensus validates the signed public burn (R19/R39) or initial R24 primary-route mint, credits R20 `ingress_total` and `live_total`, derives `AssetBase` from the governance-registered `asset_id` (rejecting `O_P` and `V^Orchard`), and deterministically computes:

```text
rho_issuance = HashToPallasBase("postfiat.asset_orchard.v2.issuance_rho", unique_origin_id || u32_le(out_idx))
```

where `unique_origin_id` is `(burn_source, burn_sequence)` or the spent R24 input nullifier `nf^old`. Because `unique_origin_id` is single-use, `rho_issuance` is strictly unique, preventing Faerie Gold collisions.
2. **Commitment recomputation and privacy boundary.** Consensus checks `g_d ≠ O_P`, `pk_d ≠ O_P`, canonical `(rcm, psi)`, recomputes `cm = NoteCommit^{OrchardZSA}_{rcm}(g_d, pk_d, amount, rho_issuance, psi, AssetBase)`, checks `cmx` is absent from the pool (R16), and appends `cmx` and its encrypted `v2` ciphertext. **Explicit privacy rules:** (a) **`note_seed` is NEVER published on-chain**—it stays strictly inside the encrypted ciphertext and is verified locally by the recipient wallet (preventing ZIP 2005 quantum-recovery forgery); (b) because `(g_d, pk_d, rcm, psi)` are public on this single bootstrap issuance (making that note permanently usable as a public `split_flag = 1` anchor for future zero-balance receivers), wallets MUST use a fresh single-use diversified address `(d, g_d, pk_d)` for the bootstrap output; spending keys, `nk`, `rivk`, and the note's future nullifier remain private.
3. **Canonical commitment-tree insertion order.** Within every transaction, consensus appends output commitments deterministically in strict order: (1) all Action `cmx^new` in `Bundle_A` order, (2) all Action `cmx^new` in `Bundle_B` order (for swaps), and (3) any Bootstrap Transparent Issuance Output `cmx` in output index order.

#### Tier 2: Companion `PricingCheck` proof for governed NAV/FX swaps

To enforce governed NAV/FX pricing (R8/R14) over odd-lot multi-action swaps without partitioning Actions by asset or sharing note openings:

1. **Unpartitioned bundles, exact leg-commitment equality, and shielded `PFT` fee accounting.** Party A proves its own mixed-asset Action bundle `Bundle_A` (`2 <= m_A <= 12`) and Party B proves its own mixed-asset Action bundle `Bundle_B` (`2 <= m_B <= 12`). Party A publishes two Pallas points `(cv_A_base, cv_A_quote)` for its net traded amounts `(+b, -q)` together with its declared native `PFT` fee contribution `fee_A` (`0 <= fee_A <= value_balance_PFT`; if a transparent fee payer covers fees, `value_balance_PFT = fee_A = 0`), choosing blinding scalars `(r_Ab, r_Aq)` such that `r_Ab + r_Aq = sum_{i in Bundle_A}(rcv_i) mod q_P`. No `cv_B_*` points are published, and Actions inside `Bundle_A` and `Bundle_B` are NEVER partitioned by asset.
2. **Normative consensus point-equality checks (handling all pairs including native `PFT`).** Validators enforce BOTH Pallas equations:

```text
(1)  cv_A_base + cv_A_quote + [fee_A]V^Orchard == sum_{i in Bundle_A}(cv^net_i)
(2)  bvk = sum_{i in Bundle_A}(cv^net_i) + sum_{j in Bundle_B}(cv^net_j) - [value_balance_PFT]V^Orchard
```

Party B's remaining fee share `fee_B = value_balance_PFT - fee_A` is absorbed naturally inside `Bundle_B`. When native `PFT` itself is the base or quote asset, `cv_A_base` (or `cv_A_quote`) commits strictly to the traded quantity `b` (or `-q`) over `V^Orchard`, while the public `[fee_A]V^Orchard` term accounts separately for Party A's fee without corrupting `(b, q)` in `PricingCheck`. Under Pallas discrete-log hardness over `{AssetBase_base, AssetBase_quote, V^Orchard, R^Orchard}`, equation (1) binds `Bundle_A` to `(b, -q)` plus `fee_A`, and a valid joint RedPallas Binding Signature under `bvk` (equation 2) forces `Bundle_B` to `(-b, +q)` plus `fee_B` and prevents off-band trades or third-asset inflation.
3. **Standalone `PricingCheck` circuit (target `k = 10` or `k = 11`, parametric blinding).** Party A locally generates one `PricingCheck` proof bound to transcript generation ID `asset_orchard.pricing_check.v2.0`, with parametric `ConstraintSystem::blinding_factors()` blinding rows and 11 public Pallas base-field inputs `(AssetBase_base.x, AssetBase_base.y, AssetBase_quote.x, AssetBase_quote.y, cv_A_base.x, cv_A_base.y, cv_A_quote.x, cv_A_quote.y, n, d, pricing_claim_field)`—where `pricing_claim_field = HashToPallasBase("postfiat.asset_orchard.v2.pricing_claim", pricing_claim_bytes)` maps the pricing claim cleanly into one 255-bit Pallas base-field element—and private witnesses `(b, q, r_Ab, r_Aq, r, slack)` enforcing:
   - `cv_A_base = [b]AssetBase_base + [r_Ab]R^Orchard` and `cv_A_quote = [-q]AssetBase_quote + [r_Aq]R^Orchard`;
   - `b, q ∈ [1, 2^63 - 1]`, `n ∈ [1, 2^63 - 1]`, and **`d ∈ [1, 2^32]`** (enforced both in R14 governance validation and in-circuit, eliminating `v1.1`'s `d > 2^32` completeness gap);
   - R8 deterministic floor rounding: `b*n = q*d + r`, `slack = d - r - 1`, and `r, slack ∈ [0, 2^32 - 1]`.
4. **Consensus governance checks.** Validators verify `Bundle_A`, `Bundle_B`, `PricingCheck`, equations (1)–(2), all RedPallas spend signatures, the joint binding signature under `bvk`, and R14's governed NAV/FX band (`abs(nD - Nd) * 10,000 <= Nd * band_bps`, active FX reservation). Observers learn neither `(b, q)` nor any spent commitment or per-Action asset role.

### V2-3. Non-custodial two-bundle PCZT swaps and leak removal

1. **Five-role PCZT swap protocol with 2-round commit-reveal RedPallas Binding Signature.** `asset-orchard-v2` replaces the shared swap builder with five trust-minimized roles:
   - **Creator:** Populates chain domain, shared anchor (within `N = 512` blocks), governed R14 pricing claim with a tight settlement/FX reservation expiry (`10–30 seconds`, bounding both Round-1 aborts and Round-2 last-mover broadcast optionality rather than leaving quotes open for the full ~17-minute anchor window), and canonical swap terms.
   - **Party A and Party B Provers/Signers (strictly local):** Each party `p ∈ {A, B}` independently verifies the R14 pricing claim and agreed `(b, q)`, builds and proves its own `Bundle_p` locally (Party A also proves `PricingCheck` locally), and signs ONLY its own RedPallas spend authorizations over the canonical `BLAKE2b-256` sighash. Both parties then execute a **2-round commit-reveal RedPallas Binding Signature** over `bvk` (fixed in `sighash` prior to Round 1) using private binding shares `bsk_p = sum_{i in Bundle_p}(rcv_i)`:
     - *Round 1 (Nonce Commitment):* Party A samples fresh CSPRNG nonce `k_A`, computes `R_A = [k_A]R^Orchard`, and sends `H_commit = BLAKE2b-256("postfiat.v2.bsig.nonce_commit", sighash || R_A)` to Party B. Party B samples fresh CSPRNG nonce `k_B`, computes `R_B = [k_B]R^Orchard`, and returns `R_B` to Party A. Committing to `R_A` before observing `R_B` prevents rogue-nonce and concurrent Wagner attacks while never publishing `B_A = [bsk_A]R^Orchard`.
     - *Round 2 (Reveal & Partial Signature):* Party A reveals `R_A` and `s_A = k_A + c * bsk_A (mod q_P)` where `R = R_A + R_B` and `c = RedPallasChallenge(R, bvk, sighash)`. Party B verifies `H_commit` and `R_A ≠ O_P`, computes `s_B = k_B + c * bsk_B (mod q_P)`, forms `s = (s_A + s_B) mod q_P`, and checks standard RedPallas `Verify(bvk, sighash, (R, s))`. Nonces `(k_A, k_B)` MUST be strictly single-use per `sighash` and zeroized immediately upon completion or abort; any retry MUST sample fresh CSPRNG nonces. Institutional gateways record desk-level Round-2 withholding/abort accountability within the 10–30 second quote window.
   - **Combiner (untrusted):** Assembles `Bundle_A`, `Bundle_B`, `PricingCheck`, and `(R, s)` into one atomic swap transaction without accessing spend keys, note openings, or blinding scalars.
   - **Validator:** Verifies all three proofs, equations (1)–(2), spend signatures, `(R, s)` under `bvk`, and R14.
2. **Removal of R18 public accounting records.** `accounting_inputs` and `accounting_outputs` are deleted; spent note commitments (`cmx`) are never published on-chain.
3. **Single-bundle R24 private-primary actions without future-nullifier disclosure.** Once a NAVCoin and its settlement asset have been bootstrapped, private-primary issue and redemption execute inside ONE single-party Action bundle (spending the paying note with `value_balance_in > 0` and creating the new output note via a `split_flag = 1` Action with `value_balance_out < 0` matched to the governed R24 route transition). Only the very first genesis mint of a new NAVCoin uses a Bootstrap Transparent Issuance Output paired with the paying Action bundle (both bound into `sighash` via `issuance_digest`). In all cases, the synthetic singleton Merkle tree, second `k = 15` proof, and future-nullifier disclosure are eliminated.
4. **v2 private withdrawals and removal of R23 disclosed withdrawals.** In `asset-orchard-v2`, a private withdrawal is a standard Tier-1 Action bundle (`>= 2` Actions) with a registry-verified positive transparent flow `value_balance_a = +withdraw_amount > 0` and a typed withdrawal policy section `(recipient, asset_id, amount, policy_id, disclosure_hash)` bound directly into the canonical `BLAKE2b-256` transaction sighash (`policy_digest`) and verified by consensus against R20, R22, and R39 (replacing `v1.1`'s standalone One-note R21 circuit). Disclosed withdrawals (R23, which publish `ak`, `nk`, and `rivk`) are omitted from `asset-orchard-v2` genesis and disabled unconditionally on `asset-orchard-v1` at a new future governance activation height `R23_DISABLE_HEIGHT`.

### V2-4. Canonical binary framing, CSPRNG batch verification, and DoS budgets

1. **Canonical binary encoding and `BLAKE2b-256` tree-hashed IDs (ZIP 244 / ZIP 246).** `asset-orchard-v2` eliminates raw embedded JSON strings (`swap_json`, `output_validity_action_json`) from consensus hashing. Every shielded transaction and atomic batch uses a unique fixed-width little-endian binary encoding. Transaction IDs, atomic batch IDs, and spend/binding sighashes use **`BLAKE2b-256`** exclusively with 16-byte domain personalization strings over typed section digests (`header_digest` binding `chain_id`, `genesis_hash`, `protocol_version`, `pool_id`; `actions_digest` explicitly binding every Action's `nf^old`, `cmx^new`, `cv^net`, `rk`, `epk[32]`, `encCiphertext`, and `outCiphertext[80]`; `issuance_digest` binding any bootstrap output and its `encCiphertext`; `pricing_digest`; `policy_digest`; `binding_digest`), enforcing non-malleability (`TR-NM`) across Rust, JS, and Python clients. Complete byte-level `v2` binary wire tables and cross-implementation test vectors will be published prior to implementation freeze.
2. **Unmodified upstream Zcash IPA `halo2_proofs`, per-`k` CSPRNG `BatchVerifier`, and fail-fast consensus rejection.** `asset-orchard-v2` **drops the 361-line vendored `halo2_proofs 0.3.2` fork** and depends strictly on unmodified upstream Zcash IPA `halo2_proofs` over Pasta curves (`zcash/halo2`, pinned release tag/commit locked at code freeze; KZG or trusted-setup backends are explicitly forbidden). Nodes derive `VerifyingKey`s deterministically from the compiled Action and `PricingCheck` circuits at startup (prewarmed per R36) and assert pinned VK fingerprints. Consensus executes **at most two upstream `halo2_proofs::plonk::BatchVerifier` MSMs per block**—one for Action bundles (`k_action ∈ {12, 13}`) and one for `PricingCheck` proofs (`k_pricing ∈ {10, 11}`), avoiding any custom multi-`k` verifier fork—using canonical `Blake2bRead<vesta::Affine, Challenge255<_>>` transcripts domain-separated by circuit generation ID (`asset_orchard.action.v2.0` and `asset_orchard.pricing_check.v2.0`). Each `BatchVerifier` MUST sample **fresh local per-validator CSPRNG randomness** (deterministic block-header batching randomness is prohibited).
   - **Fail-fast consensus block verification:** During block validation, a single failed `BatchVerifier` check rejects the entire block immediately in `O(1)` batch calls—consensus does not isolate individual bad proofs inside an invalid proposed block.
   - **Proposer/mempool batch assembly:** Only during block-proposal assembly (outside consensus validation), if a candidate batch fails `BatchVerifier`, the proposer isolates invalid transaction(s) via binary-search bisection (`O(log m)` for a single fault; `O(f log(m/f))` for `f` faults) with a cutoff to linear checks once subarray size `<= 4`.
3. **Mempool `O(1)`-first admission and verification DoS budgets (engineering targets pending benchmarks).**
   - **Strict mempool ordering:** Mempool nodes MUST execute all `O(1)` checks—canonical binary framing, wire size caps, anchor window membership, nullifier uniqueness, governance `asset_id` registry, R14 pricing band, point equality (1), and RedPallas spend/binding signatures—**strictly before** invoking `SingleVerifier`, enforcing per-peer verification rate limits, peer eviction on invalid proofs, and Action-proportional fee weights.
   - **Block and bundle caps:** Maximum `12` Actions per bundle (consistent with the `32,768`-byte bundle-proof cap at upstream Orchard proof sizes, to be tightened to measured bytes before freeze); maximum `64` Actions across at most `16` Halo2 proofs per 2-second block (supporting up to 5 two-bundle PCZT swaps per block); maximum `1,024` bytes per encrypted note ciphertext.
   - **Latency target (to validate via `orchard_proving_and_batch_budget.rs` before freeze):** `<= 150 ms` total block shielded verification across at most two `BatchVerifier` MSMs on reference 8-core validator hardware.
4. **Cycle-friendly checkpoint and nullifier accumulator interface for future Pasta recursion.** Each finalized epoch records a Pallas-native Poseidon rolling nullifier chain (`nullifier_chain_after = Poseidon("postfiat.asset_orchard.v2.nf_chain", nullifier_chain_before, nf_i)` applied in canonical block/action order) folded into:

```text
checkpoint_digest = Poseidon("postfiat.asset_orchard.v2.checkpoint",
    epoch_id, prev_checkpoint_digest, commitment_root_after, nullifier_chain_after, cumulative_actions)
```

Because both commitment-tree roots and `nullifier_chain_after` use Pallas-native hashing, validators compute checkpoints deterministically in `O(1)` per nullifier while preserving a cycle-friendly state commitment boundary for future Pasta-curve epoch recursion.

### V2-5. Quantum recoverability, institutional keys, and recipient checks

1. **ZIP 2005 / ZIP 226 quantum-recoverable note plaintexts (`leadByte = 0x03`, `d[11]`, `asset_base[32]`) and `outCiphertext` encryption.** Every `asset-orchard-v2` Action carries `epk[32]`, incoming `encCiphertext` (<= 1,024 bytes, ChaCha20Poly1305 AEAD over Pallas ECDH shared secret and BLAKE2b KDF), and outgoing `outCiphertext[80]` (encrypting `(pk_d[32], esk[32])` plus 16-byte AEAD tag under `ock = PRF^{ock}(ovk, cv^net, cmx, epk)` per ZIP 224/226/230), all bound into `actions_digest`. Incoming plaintexts begin with `leadByte = 0x03` (signaling `v2` wallet scanning/rescanning) and encode `(leadByte[1], d[11], value[8], asset_base[32], note_seed[32], memo[512])`, where `d[11]` is the 11-byte diversifier and `g_d = DiversifyHash(d)` is derived via infallible simplified-SWU `PallasHashToCurve("postfiat.asset_orchard.v2.diversify", d)`. `(rcm, psi, esk)` are derived deterministically from `note_seed` via domain-separated BLAKE2b (`H^{rcm}`, `H^{psi}`, `H^{esk}` per ZIP 2005 / ZIP 212). If Pallas/Vesta discrete-log assumptions are ever weakened, governance freezes Orchard spends (`enable_orchard_spends = false`) and enables private recovery into the isolated PQ pool via a hash-based ownership proof, mapping each registered `AssetBase` bijectively to its canonical `asset_id` in the governance registry for exact per-asset turnstile reconciliation across pools.
2. **Mandatory recipient-side validation (ZIP 212 / ZIP 2005 / ZIP 226).** Upon trial decryption of any incoming `v2` ciphertext, a wallet MUST validate that `asset_base` is a canonical, non-identity, governance-registered Pallas point, derive `g_d = DiversifyHash(d)` (verifying `g_d ≠ O_P`), recompute `(rcm, psi, esk)` from `note_seed`, verify `epk == [esk]g_d` (ZIP 212 ephemeral-key check), and verify that `NoteCommit^{OrchardZSA}` matches the on-chain `cmx`. Any failing note MUST be rejected and never credited as spendable balance.
3. **Hardened-only ZIP 32 HD keys, Bech32m spending keys, ZIP 316 Unified Keys, and `ovk`.** Institutional wallets derive spending keys exclusively along hardened ZIP 32 paths (`m / 32' / coin_type' / account'`), encode spending keys using Bech32m (ZIP 224), encode addresses and viewing keys using Bech32m ZIP 316 Unified Payment Addresses and Unified Full/Incoming Viewing Keys (no raw hex key exports), and derive the Outgoing Viewing Key (`ovk`) from `fvk` so read-only compliance auditors holding a Unified Full Viewing Key can decrypt outgoing note ciphertexts without spend authority.

### V2-6. Hard mainnet launch gates: formal proofs, audits, and tests

No live mainnet capital (including Option B capped-TVL burn-in) may enter `asset-orchard-v2` until all four assurance deliverables pass and are published:

1. **Formal DAP security model and reduction proofs.** Published formal proofs covering the exact composite protocol (Tier-1 Action + Bootstrap Transparent Issuance Output + Tier-2 `PricingCheck` + 2-round commit-reveal RedPallas Binding Signature, including adaptive counterparty corruption and concurrent signing sessions) under three security games:
   - **Ledger Indistinguishability (`L-IND`):** Conditioned on the explicit public leakage profile (transparent turnstile flows, public R14 pricing claims, per-party swap bundle arities `(m_A, m_B)` and leg direction, single-use Bootstrap Issuance openings, and R22/R39/R41 compliance predicates), no polynomial-time adversary distinguishes two valid shielded transaction sequences sharing identical public projections.
   - **Transaction Non-Malleability (`TR-NM`):** No polynomial-time adversary produces a distinct valid transaction or batch ID spending an honest note or altering bound ciphertexts, recipients, or pricing claims without the holder's spend signing key.
   - **Multi-Asset Governed Balance (`BAL` — catching in-pool counterfeiting):** For every registered asset `a`, let `V_unspent(a)` denote the total value of all valid, unspent shielded notes of asset `a` constructible by the adversary (via knowledge extraction from the adversary's proofs and witnesses). No polynomial-time adversary can cause `egress_total_a + V_unspent(a) > ingress_total_a` (ruling out both turnstile underflow and silent in-pool counterfeiting prior to withdrawal) or settle a governed swap violating R8/R14 pricing bounds beyond negligible probability.
2. **Halo2 / Pasta cryptographic parameter review (Halo IACR 2019/1021).** Independent verification of Pallas/Vesta 255-bit curve security (`~126`-bit Pollard-rho / endomorphism bound), `Challenge255` 255-bit BLAKE2b Fiat-Shamir challenge soundness, parametric `ConstraintSystem::blinding_factors()` adequacy, and unmodified upstream `halo2_proofs` per-`k` `BatchVerifier` integration.
3. **All 3 required independent external reviews (`3 of 3` passed).**
   - Independent specification fact-check verifying byte-level `v2` binary wire tables, cross-implementation test vectors, and code-to-spec conformance.
   - Independent Rust implementation review covering `crates/privacy_orchard`, `crates/node` state transitions, binary `BLAKE2b-256` codecs, and the 2-round commit-reveal PCZT signing/combining state machine (explicitly auditing concurrent-session and nonce-reuse defenses).
   - Independent Halo2 constraint-soundness audit covering every gate, lookup table, and copy constraint in both the customized Action circuit and `PricingCheck` circuit.
4. **Regression closure, measured benchmarks, and live clean-slate testnet record.**
   - Passing state-level consensus tests closing all four `v1.1` gaps: duplicate-nullifier replay across every spend path (R15), previously recorded output commitment from an otherwise fresh spend (R16), active validator proposer refusal (R37), and Solana exit-backing reconciliation across private-primary transitions (R38).
   - Measured 8-core hardware benchmarks validating `k = 12/13` Action proving, `k = 10/11` `PricingCheck` proving, proof byte sizes, and per-`k` `BatchVerifier` latency against V2-4's `<= 150 ms` block target.
   - Recorded live multi-validator execution of plain P2P shielded transfers, native `PFT` deposits, bootstrap and post-bootstrap custom-asset deposits, odd-lot two-bundle PCZT swaps (including `PFT`-leg swaps), private-primary issue/redemption, and `v2` private withdrawals on a clean-slate `asset-orchard-v2` testnet before mainnet genesis.

---

## Shipped `asset-orchard-v1` devnet-2 reference (On main today)

Everything below documents the **currently implemented `asset-orchard-v1` (`v1.1`) protocol on `public/main`** (pinned to commit `cd480946c5ea48a96d1ca20aafbcfe77341dc210`, verified unchanged in `crates/privacy_orchard` through `42cdd44e0`). Under Decision D1, this `v1.1` pool is proposed for withdrawal-only sunset once `asset-orchard-v2` is ratified and audited.

R1–R25 and R38–R41 specify `v1.1` protocol and ledger rules. R26–R28 specify historical and debug behavior. R29–R37 bind their named builders, governance, clients, and services. Validators use the [activation tables](#actions-state-and-activation), [state transitions](#pool-state-and-transitions), and [wire specification](#wire-specification). Wallet developers also use [R29–R35](#rule-r29) and the [wallet format](orchard-private-payments-v1-wallet-format.md). A dagger (†) marks an opt-in test.

## Repairs merged to main and where the spec states them

This index covers 20 November through 5 December 2026. On devnet-2, H = 2263 and S = 2264. The [chain record](#which-rules-are-in-force) distinguishes activation, rehearsal and live use. Other switches govern the rows that name them. All code and test lines use [the same main commit](https://github.com/postfiatorg/postfiatl1v2/tree/cd480946c5ea48a96d1ca20aafbcfe77341dc210).

<details open markdown="1">
<summary>Repair index by change, rule, activation, code and test</summary>

| Change | What the rule requires | Activation | Code on main | Test or record |
| --- | --- | --- | --- | --- |
| [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) | [R19](#rule-r19) links burn to note. [R29](#rule-r29) creates fresh note material. | H. Seed generation has no height. | [`orchard_policy_actions.rs:3606,1051`][source-3] | [`asset_orchard_ingress_binding_tests.rs:276,1968`][source-4] |
| [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) | [R22](#rule-r22)–[R23](#rule-r23) enforce policy on disclosed withdrawal. | H | [`execution_actions.rs:4855,4904`][source-5] | [`asset_orchard_ingress_binding_tests.rs:873`][source-6] |
| [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | [R3](#rule-r3), [R7](#rule-r7)–[R8](#rule-r8), [R10](#rule-r10) bind accumulator rows, canonical fields, padding and zero fee. | S | [`asset_orchard_circuit.rs:1179,1200`][source-7] · [`asset_orchard_sinsemilla.rs:103`][source-8] | [`asset_orchard_soundness_review_tests.rs:186,880,1290,1370`][source-9] |
| [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | [R13](#rule-r13), [R21](#rule-r21), [R24](#rule-r24) select swap v5 and one-note v3, including both primary proofs. | S | [`verify.rs:836,1174`][source-10] | [`asset_orchard_sound_circuits_cutover_tests.rs:447,1685`][source-11] |
| [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482) · [#489](https://github.com/postfiatorg/postfiatl1v2/pull/489) · [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | [R30](#rule-r30) checks schedules against the governance state at amendment. | H and S separately | [`core_chain.rs:458`][source-12] · [`shielded_bridge_governance.rs:1957`][source-13] · [`execution_actions.rs:3843`][source-14] | [`asset_orchard_ingress_binding_tests.rs:1101`][source-15] · [`asset_orchard_sound_circuits_cutover_tests.rs:2668`][source-16] · [`governance_amendment_replay_tests.rs:611`][source-17] |
| [#491](https://github.com/postfiatorg/postfiatl1v2/pull/491) · [#497](https://github.com/postfiatorg/postfiatl1v2/pull/497) | [R31](#rule-r31) reports the committed tip and prepares next-block keys. | Tip for status. Next block for proving. | [`rpc_read_summary.rs:254`][source-18] · [`asset_orchard_local_service.rs:654`][source-19] | [`rpc_read_summary_commit_tests.rs:654,711`][source-20] · [`asset_orchard_sound_circuits_cutover_tests.rs:1510`][source-21] |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | [R32](#rule-r32) checks both builders and preserves note files during a retry. | Next block under H and S | [`shielded_batch_actions.rs:271,337`][source-22] · [`asset_orchard_local_service.rs:1546`][source-23] | [`asset_orchard_sound_circuits_cutover_tests.rs:372`][source-24] · [`pftl_swapd.rs:3888`][source-25] |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | [R33](#rule-r33) accepts only the certified primary output. | Client rule. No new height. | [`pftl_swapd.rs:855,1063`][source-26] | [`pftl_swapd.rs:3441,3446,3451`][source-27] |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | [R34](#rule-r34) reconciles retries. [R35](#rule-r35) checks prover readiness and SDK files. | Next block under H and S | [`private-actions.js:240,537`][source-28] · [`private-actions.js:551,566,685`][source-139] (retry) · [`navswap-shielded.js:1110`][source-29] (gateway readiness) · [`shielded-navswap.js:696,701`][source-30] (browser readiness) · [`rpc_sdk/src/main.rs:645`][source-31] | [`test_private_actions.js`][source-137] · [`shielded-navswap.test.js:385`][source-32] · [`rpc_sdk/src/main.rs:4285`][source-33] (SDK test from #497) |
| [#519](https://github.com/postfiatorg/postfiatl1v2/pull/519) | [R36](#rule-r36) verifies vendored dependencies and honors prewarm settings. | Build and startup. No new height. The generation warmed follows S. | [`verify-vendored-halo2:34,60`][source-138] · [`transport_cli.rs:746`][source-34] | test-verify-vendored-halo2 · [`transport_cli.rs:821`][source-35] |
| [#501](https://github.com/postfiatorg/postfiatl1v2/pull/501) | [R13](#rule-r13), [R19](#rule-r19) apply at the recorded rollout heights. | Devnet-2: H = 2263, S = 2264 | [`orchard_policy_actions.rs:3606`][source-3] · [`verify.rs:836`][source-10] | [Rollout record][source-1]. Rehearsal only for the three actions. |
| [#245](https://github.com/postfiatorg/postfiatl1v2/pull/245) · [#290](https://github.com/postfiatorg/postfiatl1v2/pull/290) · [#424](https://github.com/postfiatorg/postfiatl1v2/pull/424) | [R37](#rule-r37) separates reads, batch creation and submission. | Runtime switches. No height. | [`rpc_cli.rs:2618`][source-36] · [`private_action_rpc.rs:155,328`][source-37] | test-rpc-method-inventory · [`private_action_rpc.rs:733`][source-38] |
| [21 Nov main-branch integration](https://github.com/postfiatorg/postfiatl1v2/commit/90c02da76) · [#374](https://github.com/postfiatorg/postfiatl1v2/pull/374) · [#522](https://github.com/postfiatorg/postfiatl1v2/pull/522) · [#528](https://github.com/postfiatorg/postfiatl1v2/pull/528) | [R38](#rule-r38) counts Orchard balances in bridge claims and pending state. | `orchard_aware_bridge_claim_activation_height`. No new cache gate. | [`nav_vault_asset_execution.rs:2856`][source-39] · [`admission_snapshot.rs:305`][source-40] | [`archive_bridge_supply.rs:8`][source-41] · [`mempool_admission_pending_view.rs:701`][source-42] (indirect) |
| [#212](https://github.com/postfiatorg/postfiatl1v2/pull/212) · [#217](https://github.com/postfiatorg/postfiatl1v2/pull/217) · [#223](https://github.com/postfiatorg/postfiatl1v2/pull/223) · [#234](https://github.com/postfiatorg/postfiatl1v2/pull/234) · [#236](https://github.com/postfiatorg/postfiatl1v2/pull/236) | [R24](#rule-r24) and [R38](#rule-r38) check Solana backing across the primary transition. The check reads the per-asset balances of [R20](#rule-r20), which these changes did not alter (their code dates from 17 July 2026 and their regression test came with [#482](https://github.com/postfiatorg/postfiatl1v2/pull/482)). | 1841 and 1890 on matching devnet-2 genesis | [`types/src/solana_exit.rs:20,52`][source-43] · [`orchard_state_application.rs:2131`][source-44] | No runnable test covers the Solana accounting check on a private-primary transition. [`tests/solana_exit.rs:1877`][source-45] † is an ignored test that reads a copied WAN ledger from a validator data directory and reconciles a transparent burn. [`tests/solana_exit.rs:2237`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/solana_exit.rs#L2237) covers which refund records the second release admits. |
| [#295](https://github.com/postfiatorg/postfiatl1v2/pull/295) · [#368](https://github.com/postfiatorg/postfiatl1v2/pull/368) | [R39](#rule-r39) checks asset eligibility and floors NAV redemption value. | `asset_gate_v1_activation_height` and `navcoin_vault_safety_v1_activation_height` | [`issued_asset_ledger_helpers.rs:791,844`][source-46] · [`nav_vault_asset_execution.rs:5631`][source-47] | [`train_a_regression_tests.rs:282`][source-48] · [`test-navcoin-private-redeem-output.py:26`][source-49] |
| [21 Nov main-branch integration](https://github.com/postfiatorg/postfiatl1v2/commit/90c02da76) | [R41](#rule-r41) requires public redemption for B23. [R37](#rule-r37) checks the proposer. | Route opt-in and runtime status | [`nav_vault_asset_execution.rs:5568`][source-50] · [`private_action_rpc.rs:387`][source-51] | [`b23_facility_revision3_tests.rs:397`][source-52]. No separate proposer test identified. |
| [#280](https://github.com/postfiatorg/postfiatl1v2/pull/280) · [#299](https://github.com/postfiatorg/postfiatl1v2/pull/299) | [R40](#rule-r40) separates Orchard and PQ. Migration uses a public account. | No new Orchard height | [`orchard_policy_actions.rs:3321`][source-53] · [`pq_browser.py:100`][source-54] | [`pq_browser_merge.rs:7`][source-55] † · [`orchard_proving_and_batch_budget.rs:54`][source-56] (benchmark only) |
| [#204](https://github.com/postfiatorg/postfiatl1v2/pull/204) · [#304](https://github.com/postfiatorg/postfiatl1v2/pull/304) | Secret-buffer review and CI split. No consensus change. | Documentation and CI | [`asset_orchard_note_encryption.rs:39`][source-57] · [`rust-ci.yml:134`][source-58] | `orchard-secret-zeroization-followups.md` · [`rust-ci.yml:172`][source-59] |
| [Pool report](https://github.com/postfiatorg/postfiatl1v2/commit/2eeae67c1) · [Submission record](https://github.com/postfiatorg/postfiatl1v2/commit/17a4221a3) · [#247](https://github.com/postfiatorg/postfiatl1v2/pull/247) | Pool and submission records. No consensus change. | Dated observation | [`orchard_state_application.rs:1270`][source-60] | [`network-status.md:244`][source-61]. No new test. |

</details>

## Privacy by action

**What stays private.** Validators verify a swap without seeing its note openings. The reference builder sees both parties' spend material and publishes the actual input commitment references. A deposit used by that builder can therefore be linked to its swap. A primary output publishes its own future spend marker. A disclosed withdrawal publishes viewing material as well as the opening. A private withdrawal ordinarily hides the spent commitment, although its public asset and amount can narrow the possibilities. These distinctions matter even if every proof verifies.

### Public fields and guarantees

| Action | Public consensus data | Not disclosed by the action | What observers can link | Governing rules |
| --- | --- | --- | --- | --- |
| Deposit | Burn sender, asset, amount, output commitment and ciphertext; a bound deposit also publishes `g_d`, `pk_d`, `rho`, `psi` and `rcm` | Spending keys, `nk`, `rivk`, note seed and nullifier | Reused address points can link bound deposits. The commitment is linked to the public burn | R19, R20, R29 |
| Swap | Domain, anchor, nullifiers, randomized keys, output commitments and ciphertexts, accounting commitments, asset-tag limbs, price ratio and pricing claim | Note openings, proof witnesses and amounts in isolation | The reference builder publishes its two input commitment references. Known input amounts can reveal the trade amounts. A known base fixes the quote, while rounding may leave several possible bases for a quote | R7–R18 |
| Private withdrawal | Recipient, asset, amount, policy data, nullifier, randomized key and proof statement | Note opening, owner keys and Merkle path | Its nullifier identifies this exit. Whole-note amounts can match a public deposit or primary output | R15, R17, R20–R22 |
| Disclosed withdrawal | Recipient, asset, amount, opening, nullifier, public spend key `ak`, nullifier key `nk`, viewing-key randomness `rivk`, randomized key and signature | Spend signing key and note seed | The note is opened. Reusing its viewing material can expose other incoming notes and link their later spends | R15, R20, R22–R23 |
| Private-primary issue or redemption | Route, parties, both assets and quantities, epochs, policy and pricing references, spent nullifier, output commitment and ciphertext, output-validity statement and binding | Spending keys and private opening randomness for both notes | The published output nullifier links the new note to its later spend | R13, R15–R17, R20, R24, R38–R41 |

A swap cannot split or merge notes. A public withdrawal of an unusual amount can narrow its possible source to earlier public deposits or primary outputs in that asset. Equal amounts and intervening swaps prevent that comparison from establishing ownership. A primary output's published nullifier links it directly to its later spend.

The deposit opening lets anyone recompute the note commitment. The signing and nullifier keys stay private. A disclosed withdrawal exposes `ak`, `nk` and `rivk` under R23. Together they expose incoming viewing authority for notes that reuse that key material. Other incoming ciphertexts under the same viewing key can lose confidentiality. If the matching note data is known, spends can also be linked. The spend signing secret is separate. The reference wallet derives note-specific material from its seed (R29). Consensus binds ciphertext bytes to the action. It cannot prove decryption, exclusive custody or deletion by the builder. A recipient who already has a valid wallet note can spend it even if its ciphertext becomes unavailable.

### How the reference builder constructs a swap

Each input wallet holds its own note opening and spend authorization material. The reference implementation takes both complete wallet notes into one process. It checks both notes, constructs both Merkle witnesses against the same anchor, builds the two outputs from supplied seeds, proves the swap and signs for both inputs. The local proving service supplies fresh output seeds. The other participant does not need to receive the first participant's keys. The shared builder sees the input material and the new notes. [Two-note builder](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_action_builders.rs#L1954) · [Local service](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/asset_orchard_local_service.rs#L1986)

For the holders, this delegates spend authority to the builder. The signatures establish control of the two note keys. They do not establish that two people approved the quoted terms independently. Under the stated cryptographic assumptions, the validator still checks membership, spend authority, whole-note conservation and governed pricing. It rejects reused nullifiers. An observer sees the public statement and signatures. A recipient's ability to recover an output and the builder's deletion of its copies are outside those checks.

**What the public accounting records reveal.** The reference builder puts each spent note's actual commitment in its signed input record. Both such references in the [public swap fixture](fixtures/orchard-swap-v5-public.json) match its two input notes. Users of this builder therefore reveal which earlier commitments supplied the swap, even though the openings remain private. The output references must match the two proven outputs. R18 also checks that the point sums balance. The validator does not independently prove that each signed input reference names the private witness. [Record construction](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2230) · [Node checks](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1139)

**Assumptions and evidence.** Production relies on correct circuits, signature and hash functions, release keys and atomic state updates. Public accounting commitments check point sums but cannot independently authenticate private input references. Pre-H deposits and pre-S proofs remain accepted history. Per-asset pool balances cap withdrawals. They cannot guarantee funds for every historical note. Earlier note values cannot all be inferred from roots or nullifier counts. No audit opening all early devnet-2 notes is recorded. The height-1900 report counted 177 outputs and 165 nullifiers. [Pool observation](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/privacy/overview.md#L62)

The debug Lean model proves limited one-time-spend and aggregate-conservation properties for a separate cleartext pool. It omits production cryptography, per-asset sums, fixed-width overflow and Rust failure behavior. There is no refinement proof connecting it to production. The recorded code review is non-independent. No spec fact-check or constraint-soundness review has passed. [Manifest-branch requirements](https://github.com/postfiatorg/postfiatl1v2/blob/71986ba807a8fa212483510349b834d0a40429df/superstructure/orchard/component.toml)

## Worked payment from deposit to withdrawal

Assume an empty pool, H and S active, eligible accounts and a governed price of two units of B per unit of A. A and B stand for registered issued-asset IDs. Amounts below are in their smallest units. This is a hypothetical ledger example. The separate swap fixture exercises proof verification and the commitment tree.

| Action | What passes | Pool balance after the action |
| --- | --- | --- |
| Alice deposits 10 A. Bob deposits 20 B. | Each signed burn names the asset and amount. Each opening recomputes the new note commitment (R19). Both commitments are appended. | 10 A, 20 B |
| They swap both whole notes. | The 10-atom base input requires a 20-atom quote. Two nullifiers are spent. Alice gets the 20-atom note and Bob the 10-atom note. Neither note is split and the proof fee is zero (R7–R18). | 10 A, 20 B |
| Alice withdraws 20 B to an eligible public recipient. | Her proof binds the recipient, asset, amount and applicable policy. The node checks the unused nullifier, retained anchor and pool balance. It credits the recipient and records the spend together (R15, R17, R20–R22, R39). | 10 A, 0 B |

## Actions, state and activation

A failed action commits no effect. Failure in an atomic batch rolls back the entire batch. Cleartext mint, spend and migration use the separate debug pool (R26–R28).

`H` means `orchard_ingress_binding_v1_activation_height`. It first requires a deposit opening and activates the governed-policy check for disclosed withdrawals. `S` means `asset_orchard_sound_circuits_v1_activation_height`. It first requires repaired proof generations. An activation applies to its including block. A wallet builds for the next block; archive verification uses the original including height.

For a deposit opening:

| State | Consensus requirement |
| --- | --- |
| `H` unset | Refuse an attached opening. |
| `H` set and height `< H` | Opening may be absent; if present, it must verify. |
| Height `≥ H` | Opening must be present and verify. |

Use this table when actually verifying a proof. The archive verifier can select an older key for the recorded circuit ID only before S. R26 separately recognizes a fixed list of early certified batches by chain, height and batch ID. That list does not admit another batch using the same old format.

| Execution at including height | Swap | Private withdrawal | Both private-primary proofs |
| --- | --- | --- | --- |
| `S` unset or height `< S`, ordinary | v4 | v2 | v2 |
| `S` unset or height `< S`, archive replay | v3 or v4 | v1 or v2 | v2 |
| Height `≥ S`, including catch-up or replay | v5 | v3 | v3 |

At devnet-2 tip 2262, a deposit targets H and requires an opening. A swap for the same block still uses v4. At tip 2263, a swap targets S and uses v5. The wallet must also use v3 for a private withdrawal and for both primary proofs. This is a worked boundary, not a live transaction record.

Both production circuits use Halo2 with `k = 15`. The swap statement has 28 public rows; the one-note statement has 13. The public proof-context label stays fixed across these generations. The signed circuit ID selects the verifying key. The wire specification gives the exact rows and bytes.

## Pool state and transitions

The pool stores commitments in insertion order. Its depth-32 Merkle tree uses R5. Each root-history entry contains a root and its cumulative number of leaves. When initializing missing history for a deposit or swap, record the current root and count, using the empty root at count zero. After appending all outputs of one action, append one history entry only if the root differs from the last recorded root. A cached frontier must reproduce the root obtained from the complete ordered commitment list. [Root history and frontier](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2319)

| Accepted action | Changes in execution order |
| --- | --- |
| Deposit | Apply the signed public burn to trial ledger state. Append the note commitment and ciphertext record. Credit that asset's pool balance. Update the root and validate the resulting shielded state. [Apply deposit][source-109] |
| Swap | Append both input nullifiers in public instance order. Append both commitments in output order and pair each with the ciphertext at the same index. Record the spend anchor if new to the accepted-anchor list. Update the root once, after both outputs. Pool balances stay fixed. [Apply swap](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1096) |
| Disclosed or private withdrawal | Credit the public recipient on the trial ledger and validate its asset and NAV state. Debit the asset's pool balance, append the spent nullifier and validate the shielded state. The commitment list and tree root stay fixed. [Disclosed withdrawal][source-119] · [Private withdrawal][source-114] |
| Primary issue or redemption | Apply the governed route transition on the trial ledger. Debit the input asset and credit the output asset in the pool. Append the spent input nullifier, new commitment and ciphertext. Update the root. Validate ledger and shielded state, applicable Solana accounting, and supply caps. The nested proof's output nullifier is visible but enters the spent set only when that note is spent. [Apply primary][source-121] |

The node commits the ledger and pool together when checks succeed. An atomic batch rolls back on any failed action. Its ID is the lowercase SHA3-384 digest of the ASCII domain, one zero byte, and compact typed JSON of `[chain_id, genesis_hash_hex, protocol_version, "shielded", ordered_actions]`. Use `postfiat.shielded_action_batch.atomic.v2` for an atomic batch or `postfiat.shielded_action_batch.v1` for the non-atomic form. The genesis hash here is hex text. The [batch ID serialization](#batch-id-serialization) specifies typed field order and embedded JSON strings. [Batch verification](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/consensus_artifacts.rs#L2097) · [Serialization](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/consensus_artifacts.rs#L3982)

**Pool-root example.** Start with the two `input_commitments` from the [verified swap fixture](fixtures/orchard-swap-v5-public.json). Append its two `action.output_commitments` in order. The two-leaf root equals the proof anchor. Appending to its saved frontier and rebuilding all four leaves give the same four-leaf root. The example uses a compact inner action with keys sorted lexicographically. Preserve this string when reproducing the batch ID. Serialize the typed outer action with `kind` followed by `swap_json`. Independent Rust and Python encoders produced the same batch ID. The roots are Orchard commitment-tree roots. This fixture did not produce a block or a global ledger root.

| Result | Expected hex |
| --- | --- |
| Before, 2 leaves | `f40a07c7b3a4bffc55a083abdc458787e98437cf7cb562b161a501fea5742729` |
| After, 4 leaves | `b62378090a588639e86c3285cad9c8277d9a9c9ffa1b92d8f6e3369e84eefc32` |
| One-action atomic batch ID | `8b2ca28e1968e38a913478dcad279af174a22e9afd4fb85c78b20ba4616a765caedbf43b0b110cd02c690eb682cfd234` |

## Governed state used by the verifier

Read governance and the ledger at the including block. H selects deposit binding and the disclosed-withdrawal policy check. S selects the proof generations. The records below govern pricing, eligibility and other public-ledger checks.

| Record | Selection and effect |
| --- | --- |
| Withdrawal policy (R22) | Among unpaused amendments for the public asset, select the record with the greatest `effective_height ≤ block_height`. The later amendment wins a tie. The record carries asset ID, policy ID, disclosure-schema ID and disclosure-schema hash. The global registry is active only if `asset_orchard_egress_policy_activation_height` is set and reached. [Policy records and lookup](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/shielded_bridge_governance.rs#L2962) |
| NAV route and price (R14, R24) | The route pairs a native NAV asset with its settlement asset. The finalized NAV record supplies the epoch, reserve-packet hash and finalization height. From `asset_orchard_pricing_enforcement_activation_height` the pair must match a governed route and the mode must be `at_nav_with_band`. [Pair, mode and age checks](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L5652) |
| NAV age limit (R14) | Use nonzero `asset_orchard_pricing_max_nav_age_blocks`. Otherwise use the proof profile’s nonzero `max_epoch_gap_blocks`. With neither, there is no age limit. With a bound `B`, finalization height `F` must be nonzero and the including height must be at most `F.saturating_add(B)`. Equality passes. [Exact bound](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L5731) |
| Negotiated FX price (R14) | The fix packet identifies the pair, epoch, price, fee, band, valid heights, minimum fill, capacities and fill limit. Fix state tracks pause and usage. An active reservation must match this swap’s binding. [Packet](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/fx_fix_types.rs#L27) · [Reservation](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/fx_fix_types.rs#L229) |
| Public-ledger gates (R38–R41) | The bridge claim, issued-asset eligibility and vault-safety heights govern supply, eligibility and rounding respectively. Read their parameters in the repair table. A B23 facility opts in when its v2 primary-market policy has a spread recipient. Its private redemption is refused so the public path can book the credit. [Facility opt-in](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/b23_facility.rs#L2) |

## Notes, proofs and swaps

<a id="rule-r1"></a>

**R1. Canonical asset tag.** *Consensus node.* Compute the two 128-bit asset-tag limbs from the canonical asset text using the wire-defined SHA3-384 construction. Reject noncanonical text and the all-zero limb pair.

[`asset_orchard.rs:2136`][source-62] · [`asset_tag_uses_first_256_bits_and_rejects_noncanonical_text`][source-63]

<a id="rule-r2"></a>

**R2. Pool domain.** *Consensus node and proof.* Bind the chain ID, 32-byte genesis adapter, protocol version, pool ID and note version. Chain ID and pool ID use four-byte little-endian length prefixes. Refuse a domain unequal to the node’s local domain.

[`asset_orchard.rs:2322`][source-64] · [`verify.rs:787`][source-65] · [`pool_domain_binds_chain_genesis_protocol_pool_and_note_version`][source-66]

<a id="rule-r3"></a>

**R3. Note commitment.** *Host and circuit.* Commit under `postfiat.asset_orchard.note_commit.v1` to `pool_domain[255]`, two `asset_tag[128]` limbs, `g_d[256]`, `pk_d[256]`, `value[64]`, `rho[255]` and `psi[255]`, in that order and least-significant bit first, with scalar blinding `rcm`. Append three fixed zero bits to the 1,597-bit message, yielding 160 Sinsemilla words. Reject zero value, zero blinding, identity points and noncanonical fields. From `S`, bind every consecutive bit and message accumulator, require the initial sum to be zero, and range-check every 255-bit field below the Pallas modulus. The commitment x-coordinate is `cmx`.

[`asset_orchard.rs:3920`][source-67] · [`asset_orchard_sinsemilla.rs:103`][source-8] · [`asset_orchard_circuit.rs:1179`][source-7] · [`asset_note_commitment_binds_pool_asset_value_and_points`][source-68]

<a id="rule-r4"></a>

**R4. Nullifier.** *Host and circuit.* Publish the first Poseidon output under `postfiat.asset_orchard.nullifier.v1` over note-version constant, pool domain, `nk`, `rho`, `psi` and `cmx`. The same note must produce the same nullifier in every attempt.

[`asset_orchard.rs:2426`][source-69] · [`asset_nullifier_and_output_rho_are_domain_separated`][source-70]

<a id="rule-r5"></a>

**R5. Membership.** *Circuit.* Prove a depth-32 Orchard Merkle path from `cmx` to the anchor. At each level hash the ten little-endian level bits followed by the low 255 bits of the left and right canonical fields under `z.cash:Orchard-MerkleCRH`; a failed hash yields zero. Path-position bits select left and right.

[`asset_orchard_circuit.rs:2040`][source-71] · [`swap_circuit_rejects_wrong_merkle_path`][source-72] †

<a id="rule-r6"></a>

**R6. Spend authority.** *Circuit and consensus node.* Require `rk = ak + [alpha]SpendAuthG` and `pk_d = [CommitIvk(ak,nk,rivk)]g_d`. Use the same `nk` as R4 and verify the applicable RedPallas signature under `rk`.

[`asset_orchard_circuit.rs:1869`][source-73] · [`swap_circuit_rejects_wrong_spend_authority_relation`][source-74] †

<a id="rule-r7"></a>

**R7. Whole-note conservation and output order.** *Circuit.* Let private input `0` be the **base** note and private input `1` the **quote** note. Each input is the tuple `(asset_tag_lo, asset_tag_hi, value)`. A single private Boolean selector `s ∈ {0,1}` controls the order of the complete output tuples; the selector cannot differ between limbs or value.

| `s` | Output 0 | Output 1 |
| ---: | --- | --- |
| `0` | Complete tuple from input 0 (base) | Complete tuple from input 1 (quote) |
| `1` | Complete tuple from input 1 (quote) | Complete tuple from input 0 (base) |

Equivalently, for every tuple component,

```text
out0 = in0 + s(in1 − in0)
out1 = in1 + s(in0 − in1)
```

Each value must be in `[1, 2⁶⁴−1]`. Each asset-tag limb must fit 128 bits, and the two limbs of each tag must not both be zero. Swap v5 must bind these range checks. The selector changes only output order: pricing always assigns input `0` as base and input `1` as quote.

[`asset_orchard_circuit.rs:1101`][source-75] · [`conservation_core_rejects_split_private_swap_selectors`][source-76]

<a id="rule-r8"></a>

**R8. Input-indexed, floor-rounded price.** *Circuit.* Bind the private inputs to the public pricing tuple as follows:

| Meaning | Private source | Public swap row |
| --- | --- | ---: |
| Base asset-tag low limb | Input `0` | 17 |
| Base asset-tag high limb | Input `0` | 18 |
| Quote asset-tag low limb | Input `1` | 19 |
| Quote asset-tag high limb | Input `1` | 20 |
| Positive numerator `n` | Pricing claim | 21 |
| Positive denominator `d` | Pricing claim | 22 |

Let `b > 0` be the value of input `0` and `q > 0` the value of input `1`; `n` and `d` are nonzero unsigned 64-bit integers. Require

```text
q = floor(bn/d)
r = bn − qd
slack = d − r − 1
```

and constrain both `r` and `slack` to `[0, 2³²−1]`. Thus `0 ≤ r < d`. The slack bound always holds for representable pairs when `d ≤ 2³²`, depends on `r` when `2³² < d ≤ 2³³−1`, and cannot hold when `d > 2³³−1`. R7’s private selector does not alter this input assignment, regardless of output order.

[`asset_orchard_circuit.rs:1224`][source-77] · [`asset_orchard_circuit.rs:2411`][source-78] · [`pricing_binding_accepts_deterministic_floor_rounding`][source-79]

For `b=1,000,000` and `n/d=101,234,567/100,000,000`, the only accepted quote is `1,012,345`: `r=67,000,000` and `d−r−1=32,999,999`. A quote of `1,012,346` fails.

<a id="rule-r9"></a>

**R9. Output randomness.** *Host and circuit.* For output index `j`, derive `rho` from the first Poseidon output under `postfiat.asset_orchard.output_rho.v1` over the pool domain, anchor, both nullifiers, both randomized-key coordinates and `j`, in wire order.

[`asset_orchard.rs:2498`][source-80] · [`production_helpers_encoded_note_point_and_output_rho_reject_tampered_witnesses`][source-81]

<a id="rule-r10"></a>

**R10. Swap distinctness and fee.** *Host and circuit.* Require distinct input nullifiers, distinct output commitments and proof fee zero. A swap has no change output or fee recipient. Public ingress transaction fees are unaffected.

[`asset_orchard_circuit.rs:1214`][source-82] · [`asset_orchard.rs:1300`][source-83] · [`conservation_core_rejects_duplicate_public_nullifiers_and_outputs`][source-84]

<a id="rule-r11"></a>

**R11. Action binding.** *Host and circuit.* Bind the two Poseidon outputs of the 32-field action sequence to swap rows 26 and 27. The sequence consists of five fixed proof-context constants, rows 0–25 and the pricing-claim version constant. Host and circuit must agree exactly.

[`asset_orchard_circuit.rs:2240`][source-85] · [`asset_orchard.rs:2703`][source-86] · [`h_action_and_swap_binding_hash_are_consistent`][source-87]

<a id="rule-r12"></a>

**R12. Spend signatures.** *Consensus node.* Verify both swap RedPallas signatures under their randomized keys over the wire-defined SHA3-256 preimage. It binds the recorded circuit ID, domain, public statement, raw ciphertexts, four accounting records, swap binding and zero fee.

[`asset_orchard.rs:1442`][source-88] · [`asset_orchard.rs:3273`][source-89] · [`asset_orchard_spend_authorizations_verify_and_bind_h_sig`][source-90]

<a id="rule-r13"></a>

**R13. Proof-generation selection.** *Consensus node.* Select the generation from the `S` table using including height and execution mode, load the pinned verifying-key artifact and validate cached metadata. Require the selected generation for both private-primary proofs. Reject a correctly encoded proof from any other generation.

[`verify.rs:836`][source-10] · [`verify.rs:1174`][source-91] · [`asset_orchard_sound_circuits_activation_gates_swap_egress_and_primary_live_and_replay_identically`][source-11]

<a id="rule-r14"></a>

**R14. Governed price.** *Consensus node.* Match the governed pair, epoch, reserve packet and band. For claimed `n/d`, governed `N/D` and `band_bps`, use checked unsigned-128-bit arithmetic and require `abs(nD−Nd)×10,000 ≤ Nd×band_bps`.

At-NAV pricing requires the NAV and settlement assets to match the route. The ratio is NAV per unit divided by `100,000,000`; below height 608 the divisor is `1,000,000`. The implementation compares block height alone, so this boundary applies on any chain executing this code. [Divisor selection](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L5463) From `asset_orchard_pricing_enforcement_activation_height`, require the route settlement asset, mode `at_nav_with_band`, the finalized epoch within the NAV age limit above and the band check.

Negotiated pricing requires one matching, active, unpaused, unexpired FX fix with spare capacity, zero fee and an active reservation for the swap binding. Acceptance consumes the reservation once. The packet also binds operator, epoch, minimum fill, capacities, source observation commitment and governance policy hash.

[`verify.rs:427`][source-92] · [`execution_actions.rs:5511`][source-93] · [`pricing_policy_is_provenance_neutral_and_fails_closed_on_band_epoch_packet`][source-94]

A claim of `101,500,000/100,000,000` against `101,234,567/100,000,000` differs by about 26.2 basis points: it passes a 50-point band and fails a 25-point band.

<a id="rule-r15"></a>

**R15. No double spend.** *Consensus node.* Reject a nullifier already recorded or repeated within the action. Record nullifiers only after the complete transition succeeds.

[`orchard_state_application.rs:994,1038`][source-95] · [`orchard_state_application.rs:1591`][source-96] · [`orchard_state_application.rs:1787`][source-97] · [`orchard_state_application.rs:2037`][source-98] · [`asset_orchard_ingress_and_disclosed_egress_round_trip_issued_asset`][source-99]

The cited test reaches disclosed withdrawal. Duplicate-nullifier replay lacks a dedicated regression for every spend path.

<a id="rule-r16"></a>

**R16. Fresh outputs.** *Consensus node.* Require every new output commitment to be absent from the pool. Withdrawals create no note. R10 separately rejects duplicate swap outputs.

[`orchard_state_application.rs:1001,1050`][source-100] · [`orchard_state_application.rs:1438`][source-101] · [`orchard_state_application.rs:2046`][source-102]

[R10](#rule-r10) tests duplicates within one action. No dedicated state-level regression was identified for a previously recorded output from an otherwise fresh spend.

<a id="rule-r17"></a>

**R17. Retained anchor.** *Consensus node.* Test the spend anchor against `root_history`, whose records pair each retained root with its cumulative output count. Only when that history is empty, accept the current computed root, or the empty root if there are no outputs. The separate `accepted_anchors` list records anchors used by successful swaps. It cannot establish retention. The reference implementation does not prune root history.

[`orchard_state_application.rs:2245`][source-103] · [`six_validators_refuse_pricing_rule_and_stale_anchor_swaps`][source-104] †

<a id="rule-r18"></a>

**R18. Public accounting records.** *Consensus node.* Require two input and two output records, each containing a 64-character lowercase hexadecimal commitment and a valid value-commitment point. References must be distinct within each set; output references must equal proof outputs; input and output point sums must agree. These records do not authenticate claimed input references; private conservation comes from R7.

[`asset_orchard.rs:1532`][source-105] · [`orchard_state_application.rs:1139`][source-106] · [`asset_orchard_swap_accounting_rejects_per_asset_total_change_even_if_verified`][source-107]

## Deposits, withdrawals and primary actions

<a id="rule-r19"></a>

**R19. Deposit acceptance.** *Consensus node.* Require a signed public burn of exactly the declared asset and amount, and atomically append the commitment and ciphertext and credit that asset’s pool balance. Apply the `H` table. An opening contains `g_d, pk_d, rho, psi, rcm`; require canonical nonidentity points, canonical fields and nonzero scalar, then recompute the commitment from the local domain, asset tag and burned amount.

[`orchard_policy_actions.rs:3542`][source-108] · [`orchard_policy_actions.rs:3606`][source-3] · [`orchard_state_application.rs:1401`][source-109] · [`asset_orchard_ingress_v2_binding_enforced_after_activation_and_replays_before`][source-4]

<a id="rule-r20"></a>

**R20. Per-asset balance.** *Consensus node.* For each asset, deposit and primary output increase `ingress_total` and `live_total`; withdrawal and primary input increase `egress_total` and decrease `live_total`; swaps change neither. Refuse underflow and preserve `live_total = ingress_total − egress_total`.

[`orchard_state_application.rs:1270`][source-60] · [`orchard_state_application.rs:1316`][source-110] · [`debit_asset_orchard_balance_enforces_per_asset_accounting_and_underflow`][source-111]

<a id="rule-r21"></a>

**R21. Private withdrawal.** *Circuit and consensus node.* Prove one note, expose and bind its asset tag and amount to the public asset and credit, bind domain, generation-specific circuit ID, recipient, zero fee, policy and disclosure hash, and satisfy R15, R17, R20 and R22. Commit the nullifier, debit and public credit atomically.

[`verify.rs:1143`][source-112] · [`asset_orchard.rs:2953`][source-113] · [`orchard_state_application.rs:1650`][source-114] · [`production_private_egress_full_witness_negative_mock_prover_cases`][source-115]

<a id="rule-r22"></a>

**R22. Withdrawal policy.** *Consensus node.* Apply the table after selecting the asset’s effective record. Each “pass” below concerns only policy. The signature, nullifier, balance and ownership checks still apply.

| Form and height | Effective asset record | No record, registry active | No record, registry inactive |
| --- | --- | --- | --- |
| Private withdrawal, any height | Pass only on exact policy ID and disclosure-schema hash | Refuse | Pass |
| Disclosed withdrawal, H unset or before H | Skip this check | Skip this check | Skip this check |
| Disclosed withdrawal, at or after H | Refuse: the action has no policy fields | Refuse | Pass |

[`execution_actions.rs:4855`][source-5] · [`execution_actions.rs:4904`][source-116] · [`asset_orchard_egress_policy_is_enforced_from_the_record_effective_height`][source-117] (asset policy) and [`asset_orchard_disclosed_egress_runs_governed_policy_check_after_activation`][source-6] (H)

<a id="rule-r23"></a>

**R23. Disclosed withdrawal.** *Consensus node.* Recompute the commitment, nullifier, diversified key and randomized verification key from the disclosed opening; verify the disclosed-withdrawal signature; locate the typed pool output; and apply R15, R20 and R22. This path opens ownership and uses no Merkle proof.

[`asset_orchard.rs:3726`][source-118] · [`orchard_state_application.rs:1545`][source-119] · [`disclosed_egress_authorization_verifies_and_binds_recipient`][source-120]

<a id="rule-r24"></a>

**R24. Private-primary issue or redemption.** *Circuit, consensus node and ledger.* Require an input one-note proof for the paying note and an output-validity proof for the new note under a one-leaf anchor containing its commitment. Bind route, policy, epochs, quantities, expiry, output commitment, ciphertext and compact output-validity action. Atomically commit route effects, spent nullifier, output, both asset balances and applicable bridge and global-supply checks. Both proofs use R13’s generation. The [private-primary proof statements](#private-primary-proof-statements) specify both row arrays and signing order. Redemption retains the `private_primary_issue.*` inner binding labels and issue-shaped quantity names, but uses redemption schema, binding domain and signature domain.

[`verify.rs:1174`][source-91] · [`orchard_state_application.rs:1941`][source-121] · [`private_primary_issue_builder_proves_exact_output_and_verifies_both_proofs`][source-122] †

**Primary-market calculation (R24, R39).** Let `m` be NAV atoms, `P` the finalized NAV per unit, and `A = 10^native_precision`. Start with `N = m × P` and `D = A`. If both asset valuation units have known but different scales, multiply `N` by the settlement scale and `D` by the NAV scale. A `usd_1eK` unit has scale `10^K`. For `usdc` or `micro_usd` use `10^settlement_precision`. Unrecognized units leave the starting ratio unchanged. Arithmetic is checked and the result must fit a `u64`.

| Operation | NAV principal `V` | Exact settlement atoms in the action |
| --- | --- | --- |
| Issue | `ceil(N/D)` | `ceil(V × issue_multiplier_bps / 10000)` |
| Redeem before vault safety | `ceil(N/D)` | `floor(V × redeem_multiplier_bps / 10000)` |
| Redeem from vault safety | `floor(N/D)` | `floor(V × redeem_multiplier_bps / 10000)` |

For example, if `N/D = 100.2`, the issue multiplier is 10,100 bps and the redemption multiplier is 9,900 bps, issue costs 103 atoms. Redemption returns 99 atoms before vault safety and 99 after. The reserve principal changes from 101 to 100 at the cutover. With both multipliers at 10,000 bps the same input pays out 101 before and 100 after. Redemption requires sufficient subscription-funded principal for `V`. Route, policy, price, capacity, nonce, expiry and B23 checks still apply. [Scale conversion](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L249) · [Issue](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L5443) · [Redemption](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L5631)

<a id="rule-r25"></a>

**R25. Pause handling.** *Consensus node.* For a non-atomic batch, apply the pause check at every height. For an atomic batch, first require an assigned `shielded_atomic_batch_activation_height` and an including height at or above it. Then, for either batch form, reject if `orchard_pool_paused` is true unless the batch is atomic and every action is a PQ payment. A refusal leaves state unchanged.

[`execution_actions.rs:4127`][source-123] · [`execution_actions.rs:4241`][source-124] · [`governance_pause_rejects_all_shielded_actions_before_mutation`][source-125]

## Historical and debug behavior

<a id="rule-r26"></a>

**R26. Historical actions.** *Consensus node.* Treat cleartext mint and spend and Asset-Orchard ingress v1 as replay-only. Refuse a new swap supported only by the old transcript format. Certificate-backed exceptions are limited to the exact devnet-2 chain, height and batch-ID allowlists: 31 pre-pricing swaps at heights 17–596 and 28 private withdrawals at heights 82–597, before the verifying-key pin changed. Replay permission is not permission for a live submission.

[`execution_actions.rs:4300`][source-126] · [`execution_actions.rs:4428`][source-127] · [`verify.rs:1519`][source-128] · [`legacy_cleartext_shielded_actions_are_historical_replay_only`][source-129]

<a id="rule-r27"></a>

**R27. Debug-pool one-time spend.** *Debug ledger.* A debug note whose nullifier is recorded must never be spent or migrated again.

[`privacy/src/lib.rs:198`][source-130] · [`privacy/src/lib.rs:299`][source-131] · [`mint_scan_disclose_and_spend`][source-132]

<a id="rule-r28"></a>

**R28. Debug-pool conservation.** *Debug ledger.* Debug mint adds one note. Debug spend replaces one note with a recipient note and optional change of equal total value. Migration removes exactly that note’s value. These historical test-chain rules do not model production Orchard.

[`privacy/src/lib.rs:114`][source-133] · [`privacy/src/lib.rs:198`][source-130] · [`privacy/src/lib.rs:299`][source-131] · [`rejects_bad_values`][source-134]

## Governance, clients and RPC

<a id="rule-r29"></a>

**R29. Fresh deposit material.** *Deposit builder.* Use fresh material for each new deposit unless the caller supplies a seed. Keep the same burn and note on retry. Omit the opening while H is unset. Include it once H is scheduled. [Full procedure](orchard-private-payments-v1-wallet-format.md#rule-r29)

[`orchard_policy_actions.rs:1051,3606`][source-135] · [`orchard_ingress_binding_v1_rollout_decoupling_admission_window_replay_and_seed_freshness`][source-136]

<a id="rule-r30"></a>

**R30. Scheduling H and S.** *Governance.* An unpaused scheduling amendment must name a positive height strictly after its own block. For each switch the earliest positive committed height wins. A later amendment can lower a still-future activation height. It cannot postpone, clear or disable it, even before activation. H uses the earlier applicable genesis or governance setting. Governance sets S. Replay evaluates each amendment against governance state at that block.

Suppose block 100 schedules S for 200. A proposal at block 120 for 250 cannot move S past 200. A valid amendment for 180 moves it forward to 180. At height 180 the repaired circuits apply.

[`core_chain.rs:458`][source-12] · [`shielded_bridge_governance.rs:1957`][source-13] · [`execution_actions.rs:3843`][source-14] · [`asset_orchard_ingress_binding_tests.rs:1101`][source-15] · [`asset_orchard_sound_circuits_cutover_tests.rs:2668`][source-16] · [`governance_amendment_replay_tests.rs:611`][source-17]

<a id="rule-r31"></a>

**R31. Boundary reporting and key readiness.** *Node and prover.* Report activation at the committed tip. A prover prepares for the next block. Consult the store if an earlier status summary lacks S. Retire old keys at cutover. [Full procedure](orchard-private-payments-v1-wallet-format.md#rule-r31)

[`rpc_read_summary.rs:254`][source-18] · [`asset_orchard_local_service.rs:654`][source-19] · [`rpc_read_summary_commit_tests.rs:654,711`][source-20] · [`asset_orchard_sound_circuits_cutover_tests.rs:1510`][source-21]

<a id="rule-r32"></a>

**R32. Batch assembly and retry.** *Batch builder.* Both builders check opening presence and the outer and inner circuit IDs for the intended block. Recover a newly required opening from the retained note and recompute the batch ID. Preserve note files when re-proving. Resolve inclusion before replacing the attempt. [Full procedure](orchard-private-payments-v1-wallet-format.md#rule-r32)

[`shielded_batch_actions.rs:271,337`][source-22] · [`asset_orchard_local_service.rs:1546`][source-23] · [`asset_orchard_sound_circuits_cutover_tests.rs:372`][source-24] · [`pftl_swapd.rs:3888`][source-25]

<a id="rule-r33"></a>

**R33. Certified output selection.** *Wallet.* Promote only the output identified by the certified batch. Mark it egressed if the batch also exits it. Discard superseded candidates and stop if the certified output cannot be identified. [Full procedure](orchard-private-payments-v1-wallet-format.md#rule-r33)

[`pftl_swapd.rs:855,1063`][source-26] · [`pftl_swapd.rs:3441,3446,3451`][source-27]

<a id="rule-r34"></a>

**R34. Gateway preflight and retry.** *Gateway and wallet.* A gateway reserves one set of action bytes for an intent. Each configured source reports its own view. A missing acknowledgement cannot establish what another source included.

| Situation | Required action |
| --- | --- |
| Fresh intent | Check each source's next-block schedule. Submit the saved bytes to a source that passes. Record a final Orchard refusal from a source that returns one. |
| Retry now fails preflight with a final code | Query that source's receipt for the original intent. Use a matching existing record. A failed lookup leaves its state unresolved. |
| Node receipt is `pending_unknown` or `abandoned` | The gateway resubmits the saved bytes so that node checks its ordered batches. If the gateway itself marked the whole intent abandoned, an explicit wallet retry must requeue it first. |
| No source acknowledged the intent | Return HTTP 409 only when every configured source reports the same final Orchard code. Conflicting final results give an unknown state. A partial response cannot establish unanimous refusal. |

The final codes are `asset_orchard_legacy_circuit_replay_only`, `asset_orchard_private_egress_legacy_circuit_replay_only` and `asset_orchard_ingress_v2_missing_commitment_opening`. [Detailed procedure](orchard-private-payments-v1-wallet-format.md#rule-r34)

[`private-actions.js:240,537`][source-28] · [`private-actions.js:551,566,685`][source-139] (retry) · [`test_private_actions.js`][source-137] · [`shielded-navswap.test.js:385`][source-32]

<a id="rule-r35"></a>

**R35. Prover readiness.** *Browser and SDK.* Compare the prover’s effective S and all three next-block IDs with trusted chain status. Allow a missing prover schedule only when chain status says S is unset. Different tips may agree on the same generation. Missing trusted status means unverified readiness. Validate the SDK swap file locally before sending its path. [Full procedure](orchard-private-payments-v1-wallet-format.md#rule-r35)

[`navswap-shielded.js:1110`][source-29] (gateway readiness) · [`shielded-navswap.js:696,701`][source-30] (browser readiness) and [`rpc_sdk/src/main.rs:645`][source-31] · [`shielded-navswap.test.js:385`][source-32] (browser) and [`rpc_sdk/src/main.rs:4285`][source-33] (SDK)

<a id="rule-r36"></a>

**R36. Dependency and startup checks.** *Build and verifier.* Check the vendored Halo2 patch and dependency inventory against the release source. The master prewarm switch governs both keys. When enabled, the component switches select which keys to prewarm. [Full procedure](orchard-private-payments-v1-wallet-format.md#rule-r36)

[`verify-vendored-halo2:34,60`][source-138] · [`transport_cli.rs:746`][source-34] · `test-verify-vendored-halo2`; [`transport_cli.rs:821`][source-35]

<a id="rule-r37"></a>

**R37. RPC permissions.** *RPC service.* Public admission permits ingress v2, swap and private egress. Remote batch creation has its own permission. An active validator loop refuses `private_action_submit` before reservation and also refuses `shield_batch_finality`. The loop proposes transparent batches only, so no Orchard action is included while it runs. Check proposer status before dispatch. Enabled receipt reads remain available. [Full procedure](orchard-private-payments-v1-wallet-format.md#rule-r37)

[`rpc_cli.rs:2618`][source-36] · [`private_action_rpc.rs:155,328,387`][source-37] · `test-rpc-method-inventory`; [`private_action_rpc.rs:733`][source-38]

## Public-ledger constraints

<a id="rule-r38"></a>

**R38. Bridge supply.** *Public ledger and admission.* From `orchard_aware_bridge_claim_activation_height`, add the issued family’s live Orchard balances to public supply before admitting a bridge claim. Preserve that input in pending-state admission and fee quotes. On the matching devnet-2 chain and genesis, Solana exit accounting for private-primary transitions begins at 1841, with its second release at 1890; test overrides schedule no other chain.

[`nav_vault_asset_execution.rs:2856`][source-39] · [`admission_snapshot.rs:305`][source-40] · [`types/src/solana_exit.rs:20,52`][source-43] · [`orchard_state_application.rs:2131`][source-44] · [`archive_bridge_supply.rs:8`][source-41] · [`mempool_admission_pending_view.rs:701`][source-42] (indirect) · [`tests/solana_exit.rs:1877`][source-45] † (transparent burn) · [`tests/solana_exit.rs:2237`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/solana_exit.rs#L2237) (refund records)

<a id="rule-r39"></a>

**R39. Issued-asset entry, exit and rounding.** *Public ledger.* From `asset_gate_v1_activation_height`, entry requires the asset gate to allow the sender. A holder whose eligibility lapsed can still use certain public returns, such as a burn or transfer to the issuer. That permission cannot fund a new deposit. For a shielded exit, check the recipient before public credit. Refuse a zero credit, a missing asset or any gate decision other than allow. At `navcoin_vault_safety_v1_activation_height`, private NAVCoin redemption changes base-value rounding from ceiling to floor; the later multiplier also rounds down. The quote tool `scripts/navcoin-private-redeem-output` refuses to build an output for a window that crosses that boundary. The ledger itself applies the rounding of the including height. These heights do not choose proof generations.

[`issued_asset_ledger_helpers.rs:791,844`][source-46] · [`nav_vault_asset_execution.rs:5631`][source-47] · [`train_a_regression_tests.rs:282`][source-48] · [`test-navcoin-private-redeem-output.py:26`][source-49]

<a id="rule-r40"></a>

**R40. PQ pool separation.** *Wallet and ledger.* Keep the PQ pool’s domain, keys and ledger separate; an Orchard action must never select its pool ID. Migration consists of an approved Orchard withdrawal to a public account followed by a PQ deposit from that account. The intermediate account and transfer are public.

[`orchard_policy_actions.rs:3321`][source-53] · [`pq_browser.py:100`][source-54] · [`pq_browser_merge.rs:7`][source-55] † · [`orchard_proving_and_batch_budget.rs:54`][source-56] is a benchmark only.

<a id="rule-r41"></a>

**R41. B23 facility redemption.** *Public ledger.* For a route opted into B23, refuse private redemption with `pftl_uniswap_private_redemption_disabled` and require the public facility path so its management credit is booked. Other routes follow their governed policy.

[`nav_vault_asset_execution.rs:5568`][source-50] · [`b23_facility_revision3_tests.rs:397`][source-52]

## Wire specification

Use these encodings for cross-implementation checks. The [reference wallet format](orchard-private-payments-v1-wallet-format.md) defines note plaintext, encryption and recovery.

### Action encoding

A batch tags each action with a JSON `kind`. Deposit uses `asset_orchard_ingress_v2`. A swap uses `shielded_swap_v1` and a string named `swap_json` containing the serialized swap proof action. Disclosed and private withdrawals use `asset_orchard_egress_v1` and `asset_orchard_private_egress_v1`. Primary actions use `asset_orchard_private_primary_issue_v1` or `asset_orchard_private_primary_redeem_v1`. [Batch variants](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/shielded_bridge_governance.rs#L696)

The table gives the complete member list for each record. `version` and `band_bps` are unsigned 16-bit JSON integers. Other fields in the integer column are unsigned 64-bit JSON integers. Tag limbs are strings of exactly 32 hexadecimal digits. The transport decoder accepts either case for these digits; the canonical serializer emits lowercase. Other fixed-byte cryptographic values use their own validated hex encodings. The wire examples use synthetic proof-domain identifiers such as `a651` and `pfUSDC`. In a public issued-asset burn the registered ID is 96 lowercase hexadecimal digits. Transport member order does not affect the signed bytes. The typed primary output action is reserialized in declaration order as specified below.

| Record | JSON integers | Tag limbs | Other JSON strings | Objects and arrays |
| --- | --- | --- | --- | --- |
| Deposit payload | `amount` | — | `pool_id`, `asset_id`, `output_commitment`, `encrypted_output` | `burn_transaction`, `commitment_opening` |
| Deposit opening | — | — | `g_d`, `pk_d`, `rho`, `psi`, `rcm` | — |
| Swap proof action | `version`, `fee` | — | `schema`, `pool_id`, `proof_system_id`, `circuit_id`, `pool_domain`, `anchor`, `swap_binding_hash`, `proof` | `nullifiers`, `randomized_verification_keys`, `output_commitments`, `encrypted_outputs`, `accounting_inputs`, `accounting_outputs`, `pricing_claim`, `spend_authorization_signatures` |
| Accounting record | — | — | `output_commitment`, `value_commitment` | — |
| Pricing claim | `nav_epoch`, `ratio_numerator`, `ratio_denominator`, `band_bps` | `base_asset_tag_lo`, `base_asset_tag_hi`, `quote_asset_tag_lo`, `quote_asset_tag_hi` | `reserve_packet_hash`, `mode` | — |
| Disclosed withdrawal | `amount` | — | `pool_id`, `to`, `asset_id`, `output_commitment`, `nullifier`, `nk`, `rivk`, `spend_auth_verification_key`, `spend_auth_randomizer`, `randomized_verification_key`, `spend_authorization_signature` | `note` |
| Disclosed note | `value` | `asset_tag_lo`, `asset_tag_hi` | `diversifier`, `g_d`, `pk_d`, `rho`, `psi`, `rcm` | — |
| Private withdrawal | `version`, `amount`, `fee` | `asset_tag_lo`, `asset_tag_hi` | `schema`, `pool_id`, `to`, `asset_id`, `policy_id`, `disclosure_hash`, `proof_system_id`, `circuit_id`, `pool_domain`, `anchor`, `nullifier`, `randomized_verification_key`, `exit_binding_hash`, `proof`, `spend_authorization_signature` | — |
| One-note proof action | `version`, `amount`, `fee` | `asset_tag_lo`, `asset_tag_hi` | `schema`, `pool_id`, `proof_system_id`, `circuit_id`, `pool_domain`, `anchor`, `nullifier`, `randomized_verification_key`, `exit_binding_hash`, `proof`, `spend_authorization_signature` | — |
| Primary issue or redemption | `version`, `route_epoch`, `policy_epoch`, `pricing_nav_epoch`, `mint_amount_atoms`, `settlement_value_atoms`, `expires_at_height` | `settlement_asset_tag_lo`, `settlement_asset_tag_hi`, `native_nav_asset_tag_lo`, `native_nav_asset_tag_hi` | `schema`, `pool_id`, `route_id`, `subscriber`, `ethereum_recipient`, `reservation_id`, `subscription_nonce`, `policy_hash`, `pricing_reserve_packet_hash`, `output_commitment`, `encrypted_output`, `output_validity_action_json`, `proof_system_id`, `circuit_id`, `pool_domain`, `anchor`, `nullifier`, `randomized_verification_key`, `primary_binding_hash`, `proof`, `spend_authorization_signature` | — |

For deposit batch IDs, serialize the burn object in this order: `unsigned, algorithm_id, public_key_hex, signature_hex`. Inside `unsigned` the order is `chain_id, genesis_hash, protocol_version, address_namespace, transaction_kind, signature_algorithm_id, source, fee, sequence, operation, owner, issuer, asset_id, amount`. The last five fields form the flattened burn operation. Its `operation` tag is `"asset_burn"`. The source must equal the burn owner. The issued asset ID (96 lowercase hex digits) and amount must match the deposit. `protocol_version` is an unsigned 32-bit integer. Fee, sequence and amount are unsigned 64-bit integers. All other values here are strings. [Unsigned record](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/transactions_mempool_receipts.rs#L4590) · [Burn fields](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/transactions_mempool_receipts.rs#L529) · [Deposit checks](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L3585)

The inner proof records use lowercase hex with two digits per byte and no prefix or whitespace. Field elements, scalars and compressed keys occupy 32 bytes. A binding hash and a spend signature each occupy 64 bytes. A diversifier occupies 11 bytes. An encrypted output is 1–4,096 bytes and a proof is 1–1,048,576 bytes. The 16-byte tag limb has its own case rule above. In primary actions the reservation ID, policy hash and pricing packet hash each contain 48 bytes. The subscription nonce contains 32. [Hex parsing](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L4418) · [Typed limits](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L166)

For a swap, each vector of input or output data has two entries in its prescribed order. The four accounting records are two inputs followed by two outputs in the signature. The signed burn contains `unsigned`, `algorithm_id`, `public_key_hex` and `signature_hex`. The burn is verified under the public-asset transaction rules. The deposit builder omits an absent opening. An outer primary payload carries `output_validity_action_json` as JSON text inside a string. Consensus parses the one-note proof action and signs its compact typed encoding. [Signed burn](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/transactions_mempool_receipts.rs#L4664) · [Hex-limb decoder](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L228)

The reference JavaScript gateway enforces narrower transport limits on numeric fields it serializes. Its `u64` serializer accepts unquoted integers from zero through `Number.MAX_SAFE_INTEGER` (9,007,199,254,740,991). Its `hex128` serializer requires 32 lowercase hex digits. Consensus still uses unsigned 64-bit values and the Rust limb decoder above. A quoted decimal string does not satisfy an integer field. [Gateway serializer](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/private-actions.js#L135)

#### Batch ID serialization

The node parses the outer action into its typed variant. For the batch ID it serializes the five-element array from [Pool state and transitions](#pool-state-and-transitions) as compact UTF-8 JSON. Arrays retain order. Objects representing typed structs use declaration order. There are no formatting spaces, trailing commas or final newline. Unsigned integers use ordinary decimal without leading zeroes. JSON strings quote `"` and `\`, escape control characters and retain the UTF-8 of ordinary text. Emit the variant's `kind` first, then the fields below. Skip an absent deposit opening. [Variants and payloads](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/shielded_bridge_governance.rs#L590)

| Outer variant | Fields after `kind`, in order |
| --- | --- |
| Deposit | `burn_transaction`, `pool_id`, `asset_id`, `amount`, `output_commitment`, `encrypted_output`, `commitment_opening` |
| Swap | `swap_json` |
| Private withdrawal | `version`, `schema`, `pool_id`, `to`, `asset_id`, `amount`, `fee`, `policy_id`, `disclosure_hash`, `proof_system_id`, `circuit_id`, `pool_domain`, `anchor`, `nullifier`, `randomized_verification_key`, `asset_tag_lo`, `asset_tag_hi`, `exit_binding_hash`, `proof`, `spend_authorization_signature` |
| Disclosed withdrawal | `pool_id`, `to`, `asset_id`, `amount`, `output_commitment`, `nullifier`, `note`, `nk`, `rivk`, `spend_auth_verification_key`, `spend_auth_randomizer`, `randomized_verification_key`, `spend_authorization_signature` |
| Primary issue or redemption | `version`, `schema`, `pool_id`, `route_id`, `subscriber`, `ethereum_recipient`, `reservation_id`, `subscription_nonce`, `route_epoch`, `policy_epoch`, `policy_hash`, `pricing_nav_epoch`, `pricing_reserve_packet_hash`, `mint_amount_atoms`, `settlement_value_atoms`, `expires_at_height`, `output_commitment`, `encrypted_output`, `output_validity_action_json`, `proof_system_id`, `circuit_id`, `pool_domain`, `anchor`, `nullifier`, `randomized_verification_key`, `settlement_asset_tag_lo`, `settlement_asset_tag_hi`, `native_nav_asset_tag_lo`, `native_nav_asset_tag_hi`, `primary_binding_hash`, `proof`, `spend_authorization_signature` |


For a deposit opening the nested order is `g_d, pk_d, rho, psi, rcm`. For a disclosed note it is `diversifier, g_d, pk_d, asset_tag_lo, asset_tag_hi, value, rho, psi, rcm`. The signed burn uses the typed public transaction. The batch hash commits to the literal contents of an embedded `swap_json` or `output_validity_action_json` string. Formatting around a parsed outer field disappears. Formatting inside those strings survives, with JSON escaping in the outer serialization. The primary proof binding uses a different rule: it parses the inner output-validity action and serializes its typed fields in their defined order. The sorted inner swap in the worked example is one permitted string. Two text encodings can describe the same signed swap proof and produce different batch IDs. A client following an existing reservation must therefore keep the original embedded string.

### Proof system and parameter selection

Asset-Orchard `v1.1` uses the vendored Halo2 0.3.2 verifier over Vesta, with Pasta curves 0.5.1, Orchard 0.14.0, Sinsemilla 0.1.0 and RedDSA 0.5.1. The native `v1.1` verifier uses `SingleVerifier` and `Blake2bRead<vesta::Affine, Challenge255<_>>`. Both `v1.1` production circuits use the pinned K=15 parameters. For a post-S action load the matching active swap or private-egress verifying-key assembly. Historical key files are selected only by R13. [Dependency versions](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/Cargo.lock) · [Swap verifier](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_action_builders.rs#L331) · [One-note verifier](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_action_builders.rs#L1003) · [Pinned artifacts](https://github.com/postfiatorg/postfiatl1v2/tree/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/artifacts)

**Vendored Halo2 0.3.2 provenance (on `public/main`).** `third_party/halo2_proofs` pins upstream `zcash/halo2` (`halo2_proofs 0.3.2`) at immutable commit `f6200adaa6ca064d8d2eaa6fcc5e2671232d7249` (`third_party/halo2_proofs/PROVENANCE.md`). The normalized diff checked by `scripts/verify-vendored-halo2` is 361 lines (12,958 bytes, SHA-256 `d51e2e6edaa55be0910f4a72b1fd66ef9f634f9037437247ab3d25f6eb0d7a73`) and is limited to: bounded serialization and reconstruction of pinned verifier-key assembly (`src/plonk.rs`, `src/plonk/keygen.rs`, `src/plonk/permutation.rs`, `src/plonk/error.rs`); one crate-level lint compatibility attribute (`src/lib.rs`); one whitespace-only cleanup (`src/multicore.rs`); and the optional `halo2_legacy_pdqsort` compatibility feature (`Cargo.toml`, SHA-256 `63c2f431c3bfd6b44fee7a4caf980a332edbb5d7ca7a49fe1b12801a59dbaa15`). No proving algorithm, verifier equation, Fiat-Shamir transcript, field, curve, or proof encoding is modified. Independent cryptographic review of this patch remains an open launch gate under [V2-6](#v2-6-hard-mainnet-launch-gates-formal-proofs-audits-and-tests).

The verifier matches the recorded circuit ID to both release metadata values below. The release VK hash covers the generation's fixed attestation bytes. The runtime fingerprint covers Halo2’s pinned representation of the loaded key. Each uses its circuit family’s hash domain. R13 determines when each generation is eligible. [Swap release pins](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L2997) · [One-note release pins](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L3528)

| Recorded generation | Release VK hash | Runtime pinned VK fingerprint |
| --- | --- | --- |
| Swap v5 | `2fe02278a0688ac3f3a4c6f06b6e6d46e64830b599cd064e0829e0d99da58e88920432e3af7f3c0a7466ec8186012eca` | `bb7b76d052d63ddf3ad1ca7ca08a2a81959e65a99460c4eef01101e7781db0494c7d3c8d9c1ae8bebd434ad9115972f2` |
| One-note v3 | `7714628936ba25d3220644444d776559b5b746ba91b23b0b6cea99e29a0e194c3e5e8e3d16a5f60e09ee04ca1af1b04f` | `486b9a03e593c96670849d47519a6b65fb8ff5cf65070ea2a1f97c836f0489f6ed79e265e35406a8cbaa1db4ebfdab70` |
| Swap v4 | `640e83ff0edc500eae1499eebf8c658097088de0b0e44ed6dd10906f158bbf55b781772a43fff839095ed7431823b828` | `1b38a9d9906cbfce9addf9a500a1b4bec720a33118507946f427a628772fac48f1786bffa390a5254db215fadf7f3460` |
| One-note v2 | `a8e020b877a45f9691a266990e3466b52b1518518d3a5264f9725be201b9884db80d4c9cb457c29020e65cfefa85d6be` | `d29cab6577eb9d968ec67d9134844c605f88ddd0241ce1147fc364e882f259a35318b869a95927be3fdb1e2e521ed4cc` |
| Swap v3 | `f8d58f14e008bef29905530f11ebdee800dacc44f19d1a52de902be643f0fbaa13074c91c12799a2fb91fa6b30fef06c` | `0cd57d13af7cd85965c4be283b40243d0fb582b7d5c99d77237b7f72dd18529879eb776b4ac0cd04bbe2198393c4eb97` |
| One-note v1 | `3e850f6d1d0b2df310fd5b48c1917bbce7d0397fdd0bb6eaff75e02556edf382145df6c8c3ca5d6612ec5d8e94eb8520` | `a5118831487dc46577a66806ce11d3a10b977ce0fd4d12552d9728b6b64e63283266b5fe6adc2d5d75ab3d83e3a38114` |

### Common encodings

`Base(n)` embeds an unsigned integer in the Pallas base field. `field_enc(x)` and `scalar_enc(x)` are the canonical 32-byte little-endian representations in their respective fields. The Poseidon hash-name field is `const_field(name)`: apply the hash-to-base algorithm below with domain `postfiat.asset_orchard.const.v1` and the UTF-8 name as the message. [Constant domain](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2369) · [Field encodings](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L4039)

Unless stated otherwise:

- integers use fixed-width little-endian encoding;
- field elements and compressed nonidentity Pallas points use 32 bytes;
- `L(x)` means `u32_le(byte_length(x)) || x`;
- JSON hex fields are decoded only where the preimage calls for bytes; accounting references remain length-prefixed text;
- a ciphertext is an opaque encoded byte string to consensus and is limited to 4,096 bytes;
- a proof is limited to 1 MiB.

#### Asset tag

Use the UTF-8 bytes of the asset ID. Refuse an empty string, more than 128 bytes, ASCII control bytes, or leading or trailing whitespace under Rust `str::trim`. Hash the original bytes without case folding or Unicode normalization. R1 computes:

```text
SHA3-384(
    ASCII("postfiat.asset_orchard.asset_tag.v1") ||
    u32_le(len(asset_id_bytes)) ||
    asset_id_bytes
)
```

Bytes 0–15 and 16–31 are interpreted as little-endian 128-bit limbs. The pair must not be zero.

Complete example for asset ID `a651`:

```text
asset bytes:       61 36 35 31
length prefix:     04 00 00 00
SHA3-384 digest:   2a1b2c06b83e0e5de291d9e2ebc1189f
                   a3891a7c89864eb455ea4891a9523986
                   aa29c106d90668f25c20679c0afc6e14
tag.lo numeric:    9f18c1ebe2d991e25d0e3eb8062c1b2a
tag.hi numeric:    863952a99148ea55b44e86897c1a89a3
```

#### Pool domain

The 32-byte genesis adapter is:

```text
SHA3-256(
    ASCII("postfiat.asset_orchard.chain_genesis_32.v1") ||
    u32_le(48) ||
    raw_genesis_hash_48
)
```

The pool-domain input is:

```text
L(chain_id) ||
genesis32 ||
u32_le(protocol_version) ||
L(pool_id) ||
u16_le(note_version)
```

Call this input `msg`. Set `dst` to the ASCII bytes of `postfiat.asset_orchard.pool_domain.v1`. Starting at counter 0, compute SHA3-512 over the raw ASCII domain `postfiat.hash_to_pallas_base.v1`, then `L(dst) || L(msg) || u32_le(counter)`. Read the first 32 digest bytes as a little-endian integer. Return the first candidate below the Pallas base modulus `40000000000000000000000000000000224698fc094cf91b992d30ed00000001`. See `asset_orchard.rs:4143,4187`.

For chain `postfiat-local`, 48 zero genesis bytes, pool `asset-orchard-v1` and both versions set to 1, the expected bytes are:

```text
genesis32   eed43546cd054af866d57e471c65f9710595f80869d17a346d6d03d0b0489d29
pool domain bbdc6b5c57a0c2c71d2d9fe6ea448cf01f561847e909ebb5d2f1a49eb7d4cf34
counter     1
```

#### Poseidon convention

Use P128Pow5T3 over the Pallas base field, width 3 and rate 2, starting from zero. Absorb:

1. the field encoding of the hash name;
2. the field count;
3. the fields in order.

Pad an odd final rate block with one zero. The name constant is:

```text
HashToPallasBase("postfiat.asset_orchard.const.v1", name)
```

R11 uses `postfiat.asset_orchard.h_action.v1` and takes both rate outputs.

#### Note commitment, nullifier and output randomness

For R3, concatenate the low bits in this order. Each point contributes all 256 bits of its compressed 32-byte encoding. Append three zero bits. The result contains 160 ten-bit words. Commit with Sinsemilla under `postfiat.asset_orchard.note_commit.v1` and blinding scalar `rcm`. The note identifier `cmx` is the affine x-coordinate of the nonidentity commitment.

```text
pool_domain:255 | tag.lo:128 | tag.hi:128 | g_d:256 | pk_d:256
value:64 | rho:255 | psi:255 | zero:3
```

R4 and R9 take the first rate output of the following Poseidon sequences. The name and field count are absorbed as specified above. Coordinates are Pallas base elements; `j` is 0 or 1.

```text
nullifier = Poseidon("postfiat.asset_orchard.nullifier.v1",
    const_field("asset_orchard_note_version_1"), pool_domain, nk, rho, psi, cmx)[0]
output_rho[j] = Poseidon("postfiat.asset_orchard.output_rho.v1",
    pool_domain, anchor, nf[0], nf[1], rk[0].x, rk[0].y, rk[1].x, rk[1].y, j)[0]
```

**Byte check.** For these three functions set pool domain to 1, tag limbs to (1, 2), amount to 42, `rho` to 5, `psi` to 6, `rcm` to 7 and `nk` to 8. Use the public point below for both note points and both randomized verification keys. For the output computation use anchor 2, the computed nullifier first and field element 4 second. Each line below is a canonical 32-byte encoding. This vector checks the three functions individually.

```text
point          63c975b884721a8d0ca1707be30c7f0c5f445f3e7c188d3b06d6f128b32355b7
cmx            2a5e971cb3e85a4e798dad15069456cb7ab342af2ed5aee9826d095c68b8cf3f
nullifier      3c0004a642e6719e65a9fba541ed3e77543e07ba19ae01056c44b5d59a208729
output_rho[0]  f9bb23b42257aad663f46be2f29ba7fc59f80382bc70ccdf155fa2ca3670cb35
output_rho[1]  4555f2f4a517c003e3fc0b66d7d1ced2c32ff3ba485f80c885ffaa96e29bb20b
```

### Binding hashes and key derivation

Hash names below use FIPS SHA-3. `const_field`, `text_to_field` and `bytes_to_field` use the pool-domain counter construction with the indicated label.

`const_field(name) = HashToPallasBase("postfiat.asset_orchard.const.v1", ASCII(name))`.
`text_to_field(label,text) = HashToPallasBase(label, UTF8(text))`.
`bytes_to_field(label,bytes) = HashToPallasBase(label, bytes)`.

`Poseidon2` returns both fields under the Poseidon convention above.

Exact identifiers are:

| Kind | Literal |
| --- | --- |
| Pool | `asset-orchard-v1` |
| Proof system | `postfiat.privacy.asset-orchard-halo2.v1` |
| Swap schema | `postfiat-asset-orchard-swap-action-v2` |
| Disclosed-egress schema | `postfiat-asset-orchard-disclosed-egress-v1` |
| Private-egress schema | `postfiat-asset-orchard-private-egress-action-v1` |
| Primary issue schema | `postfiat-asset-orchard-private-primary-issue-action-v1` |
| Primary redemption schema | `postfiat-asset-orchard-private-primary-redeem-action-v1` |
| Swap circuit IDs | `asset_orchard.swap.pricing_bound.v3`, `.v4`, `.v5` |
| Private-egress and primary circuit IDs | `asset_orchard.private_egress.v1`, `.v2`, `.v3` |

The frozen proof-binding IDs are swap `.v3` and private-egress `.v1`, independently of the generation-specific recorded circuit ID signed by the action.

#### Ciphertext and pricing commitments

For output index `i ∈ {0,1}`:

```text
digest = SHA3-384(
  ASCII("postfiat.asset_orchard.encrypted_output_hash.v1") ||
  u8(i) || L(raw_ciphertext)
)
```

The three fields are the little-endian `u128` values of `digest[0..16]`, `digest[16..32]`, and `digest[32..48]`.

The pricing-claim digest is:

```text
SHA3-384(
  ASCII("postfiat.asset_orchard.pricing_claim.v1") ||
  u64_le(nav_epoch) ||
  raw_48_bytes(reserve_packet_hash) ||
  u64_le(ratio_numerator) ||
  u64_le(ratio_denominator) ||
  L(UTF8(mode)) ||
  u16_le(band_bps) ||
  u128_le(base_asset_tag_lo) ||
  u128_le(base_asset_tag_hi) ||
  u128_le(quote_asset_tag_lo) ||
  u128_le(quote_asset_tag_hi)
)
```

Its three fields are consecutive little-endian 128-bit digest limbs. Epoch and ratio terms are nonzero; `mode` is `at_nav`, `at_nav_with_band`, or `negotiated`; `band_bps ≤ 10000`.

#### Swap and private-egress action bindings

The swap action sequence is, in order:

```text
const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
const_field("circuit:asset_orchard.swap.pricing_bound.v3")
const_field("schema:postfiat-asset-orchard-swap-action-v2")
const_field("pool:asset-orchard-v1")
const_field("note_version:1")
swap_instance[0] ... swap_instance[25]
const_field("pricing_claim_version:1")
```

Apply `Poseidon2("postfiat.asset_orchard.h_action.v1", sequence)`. The two outputs occupy swap rows 26–27. The 64-byte swap-binding hash is `field_enc(output[0]) || field_enc(output[1])`.

The private-egress action-context sequence is:

```text
const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
const_field("circuit:asset_orchard.private_egress.v1")
const_field("schema:postfiat-asset-orchard-private-egress-action-v1")
const_field("pool:asset-orchard-v1")
const_field("note_version:1")
one_note_instance[0] ... one_note_instance[10]
```

Apply `Poseidon2("postfiat.asset_orchard.private_egress.h_action.v1", sequence)`. Its outputs are one-note rows 11–12; their concatenated field encodings form the 64-byte private-egress action-binding hash.

The private-egress exit-binding sequence is:

```text
const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
const_field("circuit:" || supported_recorded_circuit_id)
const_field("schema:postfiat-asset-orchard-private-egress-action-v1")
const_field("pool:" || pool_id)
const_field("note_version:1")
text_to_field("private_egress.chain_id", chain_id)
bytes_to_field("private_egress.genesis_hash", genesis32)
Base(protocol_version)
pool_domain
text_to_field("private_egress.to", recipient)
text_to_field("private_egress.asset_id", asset_id)
Base(amount)
Base(fee)
text_to_field("private_egress.policy_id", policy_id)
text_to_field("private_egress.disclosure_hash", disclosure_hash)
```

Apply `Poseidon2("postfiat.asset_orchard.private_egress.exit_binding.v1", sequence)`. Concatenate its two field encodings to obtain the 64-byte exit-binding hash used in rows 9–10 and the private-withdrawal signature.

#### Private-primary output action and binding

`output_validity_action` is compact `serde_json::to_vec` output with this exact field order:

```text
version
schema
pool_id
proof_system_id
circuit_id
pool_domain
anchor
nullifier
randomized_verification_key
asset_tag_lo
asset_tag_hi
amount
fee
exit_binding_hash
proof
spend_authorization_signature
```

Consensus serializes the parsed action in declaration order without whitespace for this hash. The outer transport JSON may have different formatting. Each value uses its declared Rust serde representation; `asset_tag_lo` and `asset_tag_hi` use the hexadecimal `u128` serializer. Hash those reserialized bytes in the binding below. Include the same bytes, length-prefixed, in the outer signature preimage.

Both issue and redemption use the field labels `private_primary_issue.*` below. Redemption changes the outer schema and the binding and signature domains. It retains the wire field names, including `mint_amount_atoms` for the NAVCoin quantity and `settlement_value_atoms` for the settlement quantity. In the binding, IDs explicitly marked raw are hex-decoded. In the signature, `L(reservation_id)`, `L(subscription_nonce)`, `L(policy_hash)` and `L(pricing_reserve_packet_hash)` all frame the literal hex text. The primary binding contains these fields in order:

```text
1  const_field("proof_system:postfiat.privacy.asset-orchard-halo2.v1")
2  const_field("circuit:" || recorded_circuit_id)
3  const_field("schema:" || primary_schema)
4  const_field("pool:" || pool_id)
5  const_field("note_version:1")
6  text_to_field("private_primary_issue.chain_id", chain_id)
7  bytes_to_field("private_primary_issue.genesis_hash", genesis32)
8  Base(protocol_version)
9  pool_domain
10 text_to_field("private_primary_issue.route_id", route_id)
11 text_to_field("private_primary_issue.settlement_asset_id", settlement_asset_id)
12 text_to_field("private_primary_issue.native_nav_asset_id", native_nav_asset_id)
13 text_to_field("private_primary_issue.subscriber", subscriber)
14 text_to_field("private_primary_issue.ethereum_recipient", ethereum_recipient)
15 bytes_to_field("private_primary_issue.reservation_id", raw_48_bytes(reservation_id))
16 bytes_to_field("private_primary_issue.subscription_nonce", raw_32_bytes(subscription_nonce))
17 Base(route_epoch)
18 Base(policy_epoch)
19 bytes_to_field("private_primary_issue.policy_hash", raw_48_bytes(policy_hash))
20 Base(pricing_nav_epoch)
21 bytes_to_field("private_primary_issue.pricing_reserve_packet_hash",
                  raw_48_bytes(pricing_reserve_packet_hash))
22 Base(mint_amount_atoms)
23 Base(settlement_value_atoms)
24 Base(expires_at_height)
25 output_commitment
26 encrypted_output_hash[0]
27 encrypted_output_hash[1]
28 encrypted_output_hash[2]
29 Base(settlement_asset_tag_lo)
30 Base(settlement_asset_tag_hi)
31 Base(native_nav_asset_tag_lo)
32 Base(native_nav_asset_tag_hi)
33 bytes_to_field("private_primary_issue.output_validity_action",
                  compact_output_validity_action_json)
```

Compute the three ciphertext limbs at output index 0. Use `Poseidon2("postfiat.asset_orchard.private_primary_issue.binding.v1", fields)` for issue and `Poseidon2("postfiat.asset_orchard.private_primary_redeem.binding.v1", fields)` for redemption. The 64-byte expected binding is the two output field encodings in order.

#### Disclosed-withdrawal authorization

The disclosed signature preimage is:

```text
ASCII("postfiat.asset_orchard.disclosed_egress.sighash.v1") ||
u16_le(1) ||
L("postfiat-asset-orchard-disclosed-egress-v1") ||
L(chain_id) || genesis32 || u32_le(protocol_version) ||
L(pool_id) || pool_domain ||
L(recipient) || L(asset_id) || u64_le(amount) ||
output_commitment || nullifier ||
compressed_ak || scalar_enc(alpha) || compressed_rk
```

Hash once with SHA3-256 and verify under `rk`. For the note vector above use its `cmx` and nullifier, recipient `alice`, asset `a651`, amount 42, pool domain 1, chain `postfiat-local`, an all-zero 32-byte genesis adapter (`genesis32` is 32 zero bytes, not the adapter of a zero genesis hash), protocol version 1 and pool `asset-orchard-v1`. Use the vector point for both keys and scalar zero for the signature-preimage randomizer. The expected digest is `a61fa544961f206d925c020f91dcf0ac406b8eced3145998e777c8f3e16fb773`. This checks serialization only.

#### CommitIvk and accounting commitments

For nonidentity `ak`, let `ak_x` be its affine x-coordinate. Orchard `CommitIvk` is Sinsemilla `CommitDomain("z.cash:Orchard-CommitIvk").short_commit` over the first 255 little-endian bits of `ak_x`, followed by the first 255 little-endian bits of `nk`, with blinding scalar `rivk`. The result is `ivk`, and:

```text
pk_d = [ivk]g_d
```

`PallasHashToCurve(prefix, message)` is `pallas::Point::hash_to_curve(prefix)(message)` in Pasta curves 0.5.1. It expands the message with BLAKE2b XMD using the domain `prefix || "-pallas_XMD:BLAKE2b_SSWU_RO_"`. Reduce each of the two 64-byte big-endian outputs modulo the base-field modulus. Apply simple SWU to each field, add the two points on the auxiliary curve, then apply the Pallas degree-three isogeny. The pinned library provides the curve constants. [Hash-to-field](https://docs.rs/pasta_curves/0.5.1/src/pasta_curves/hashtocurve.rs.html) · [Curve map](https://docs.rs/pasta_curves/0.5.1/src/pasta_curves/curves.rs.html)

For accounting tag `tag`, amount `v > 0`, and scalar blinding `r`:

```text
G_tag = PallasHashToCurve(
  "postfiat.asset_orchard.swap_accounting.value_commitment_g.v1",
  u128_le(tag.lo) || u128_le(tag.hi)
)
H = PallasHashToCurve(
  "postfiat.asset_orchard.swap_accounting.value_commitment_h.v1",
  ASCII("H")
)
ValueCommitment = [v]G_tag + [r]H
```

The reference builder fills each input reference from the corresponding spent note and each output reference from the newly built note. It derives both input blindings and the first output blinding. For output 1 it uses `r_out1 = r_in0 + r_in1 − r_out0` in the Pallas scalar field. Equal blinding sums and R7's preserved asset-and-value pairs make the value-commitment sums equal. R18 checks point equality on the submitted records. [Reference builder](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2240)

#### Complete public swap vector

The fixture uses synthetic asset IDs valid for the proof library. A live issued-asset burn requires the registered 96-hex-digit ID. In this fixture the swap exchanges 10 `a651` atoms for 20 `pfUSDC` atoms at `2/1`. Both input commitments are in its two-leaf tree. With no fee or change, the outputs carry the full 20- and 10-atom values to their new owners. The R8 remainder and slack are both zero. Here the base amount fixes the quote amount exactly.

The pinned builder created two notes, encrypted the outputs, proved the v5 swap and signed its digest. A second process read back the saved action, verified its proof and both signatures, and rebuilt all 28 public rows. A separate Python encoder reproduced the signature digest, the two ciphertext digests, the pricing digest and the corresponding instance rows. The fixture specifies the isolated chain domain, all public fields, actual proof, signatures and each expected row. Reproving may change randomized bytes. An independent verifier must accept the stored bytes and reproduce the stated digest. No validator or ledger accepted this local example. [Public swap and expected rows](fixtures/orchard-swap-v5-public.json)

```text
signature digest   e419793977e5726e5b1de4b5f83d06478b827111192f1e17769dc1cbb9fbc881
instance row 0     6dae7f9cc03d6203629fb864db02a6d6bb3116b6f1f300eaf29d5cc8f88f530b
instance row 27    70c1de289304771a4dc9cee5d4c339bee198cb9e9702ec9104e74ca22dabfd22
```

#### Public interoperability example

These are encoding inputs. They do not describe a payment. Use the Orchard SpendAuth generator for all public points, pool domain 1, anchor 2, nullifiers 3 and 4, output commitments 5 and 6, and the single-byte ciphertexts ASCII A and B. Use the tag limbs (1, 2) and (3, 4), a unit price, epoch 1, a zero 48-byte reserve packet, mode `at_nav`, band 0 and fee 0. Amount and blinding for the value commitment are both 1. For CommitIvk use `ak = SpendAuthG`, `nk = rivk = 1`.

For the one-note example, use the first key, tag and nullifier with amount 1. For its exit binding, use chain `postfiat-local`, an all-zero 32-byte genesis adapter, protocol version 1, the v1 pool ID and v3 egress ID, recipient `alice`, asset `a651`, policy `default` and a disclosure hash of 96 ASCII zeros. The tag and asset ID are independent inputs to these individual functions. Compare the following lowercase hex bytes. Each long binding line is two consecutive field encodings.

```text
Pricing SHA3-384  ee55fbf5ad0c872f6dd49aba1e31d79b8a94c61d168a5843a94d324d828a10094a02fbebdbdf06ec60f2e144e47118dd
Swap binding      612a4fb5222f79ba8750e126325827e260e02229c4479409c915192071fc1d2ba23f128cd99c5af170de1c4e72c85a62608fb1a67ac80ea5dbc4cfabc6b4502f
Exit binding      bc6115dc743109a38d067e5dc7e28e3af01574c4d3ff78f3ca8219a0eab21f044fed4ed56213e88f1798a9f0b1237674bf7eae8536b5fa328587dd4b3cf24e33
One-note context  231c8d801fcebd1521ac969562809e8851f049a373982da41a5b770cb779b21ffe5b19caa87c6b99c2334219bbeb83fcb411398d83e36b80854a647196813626
Value commitment  1765db33559daf1dc818539992e572e729a214856bf2478cadb5c059435c7386
CommitIvk         9e2eae8b486e60a89e10fb4af2dc72be8c277c533afd93da8c66858ae0e57710
```

### Public proof instances

#### Swap instance: 28 rows

| Rows | Bound fields |
| --- | --- |
| 0–1 | Pool domain; anchor |
| 2–7 | Two nullifiers; then x and y for each randomized verification key |
| 8–15 | Two output commitments; then three 128-bit ciphertext-hash limbs for each output |
| 16–22 | Zero fee; two limbs for each public asset tag; price numerator; price denominator |
| 23–25 | Three pricing-claim-hash limbs |
| 26–27 | Two action-hash elements |

The R11 action hash absorbs exactly 32 fields: five proof-context constants, rows 0–25, and the pricing-claim version constant. The host and circuit must construct the same sequence. See `asset_orchard.rs:2774,4021`.

#### One-note instance: 13 rows

| Row | Bound field |
| --- | --- |
| 0 | Pool domain |
| 1 | Anchor |
| 2 | Nullifier |
| 3 | Randomized verification key x-coordinate |
| 4 | Randomized verification key y-coordinate |
| 5 | Public asset-tag low limb |
| 6 | Public asset-tag high limb |
| 7 | Public amount |
| 8 | Fee |
| 9 | Exit-binding hash element 0 |
| 10 | Exit-binding hash element 1 |
| 11 | Action-context element 0 |
| 12 | Action-context element 1 |

Current implementation: `asset_orchard.rs:2679`.

The proof-context label remains stable where the public row shape is unchanged. Swap v5 retains `circuit:asset_orchard.swap.pricing_bound.v3`. Private-withdrawal v3 retains `circuit:asset_orchard.private_egress.v1`. The signed recorded circuit ID remains generation-specific.

#### Private-primary proof statements

R24 requires two 13-row statements. The input proof spends a note in the pool. The output-validity proof checks the one new note. Apply the S generation rule to both.

| Rows | Input proof | Output-validity proof |
| --- | --- | --- |
| 0 | Chain's pool domain | Same domain |
| 1 | Retained root for the spend | Root of a singleton tree containing only `output_commitment` |
| 2 | Input note's nullifier | New note's nullifier |
| 3–4 | Input randomized key x, y | New note's randomized key x, y |
| 5–6 | Input asset tag, low and high limbs | Output asset tag, low and high limbs |
| 7 | Issue: settlement paid. Redemption: NAV burned. | Issue: NAV issued. Redemption: settlement returned. |
| 8 | Zero fee | Zero fee |
| 9–10 | First and second field of `primary_binding_hash` | First and second field of the nested `exit_binding_hash` |
| 11–12 | One-note action context over this input statement | One-note action context over this output statement |

For issue, the input uses the settlement tag and `settlement_value_atoms`. The output uses the NAV tag and `mint_amount_atoms`. Redemption reverses these roles. To compute the singleton root, start with the output commitment as the left node and the Orchard empty leaf (field element 2) as the right sibling. At each level from 0 through 31, set the node to R5’s hash of the node and sibling. Set the next empty sibling to the same level’s hash of the old sibling with itself. The final node must equal the inner anchor. [Singleton tree](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_action_builders.rs#L2344) [Input statement](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2097) · [Output verification](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1253)

Construct the inner exit binding and spend signature first. Use the [private-egress binding](#swap-and-private-egress-action-bindings) and [signature preimage](#private-withdrawal-spend-signature). Use the lowercase output commitment hex as the recipient, the output asset and amount, and a zero fee. The policy text is `private-primary-output-validity-v1` for issue or `private-primary-redeem-output-validity-v1` for redemption. The disclosure field carries the literal route ID. Sign with the new note's randomized spend key. Use the signed nested action, in compact field order, in both the [primary binding](#private-primary-output-action-and-binding) and the [input signature](#private-primary-spend-signature). Sign the latter with the input note's randomized spend key.

The [issue and redemption fixture](fixtures/orchard-primary-v3-public.json) contains both signed public actions, all four proofs, and the four 13-row arrays. It uses an isolated local chain domain and synthetic asset names for the proof verifier. Issue spends 1,005,000 `pfUSDC` atoms to create 1,000,000 `a651` atoms. Redemption spends 1,000,000 `a651` atoms to create 999,500 `pfUSDC` atoms. Each action must pass proof and signature verification. A fresh verifier accepted both actions. A separate byte encoder reproduced the four SHA3-256 digests below. No block inclusion or public-ledger transition was exercised.

| Operation | Input signature digest | Output-validity signature digest |
| --- | --- | --- |
| Issue | `fe6c983f3ba45dcc94bd4401429b003824fc480569f7e7bfe97165a247beae32` | `5dc15f0e3ffc6e1880edde31f8fdf0f2dc1d8e2b9e6425e81f5da04b15f576cb` |
| Redeem | `1efc4bcedfe8d90d4136336cd197fd8804cc6f69e38b121ce642f2855b827151` | `6e1620394b326ba78688c9ac87fd315811cf085efa013b82358d82bbd671b278` |

### Signature preimages

#### Swap spend signature

Hash the following concatenation once with SHA3-256:

1. Raw ASCII `postfiat.asset_orchard.swap.sighash.v1`, `u16_le(1)`, `L(chain_id)`, `genesis32`, `u32_le(protocol_version)`.
2. `L(pool_id)`, `L(proof_system_id)`, `L(recorded_circuit_id)`, `L(action_schema)`.
3. Pool domain, anchor, both nullifiers, both compressed randomized keys, both output commitments.
4. `L(first_raw_ciphertext)`, `L(second_raw_ciphertext)`.
5. Two input accounting records, then two output accounting records. Each record is `L(output_commitment_hex_text) || L(value_commitment_hex_text)`.
6. Raw 64-byte swap-binding hash and `u64_le(fee)`. The fee must be zero.

Current implementation: `asset_orchard.rs:3273`.

#### Private-withdrawal spend signature

Hash the following concatenation once with SHA3-256:

1. Raw ASCII `postfiat.asset_orchard.private_egress.sighash.v1`.
2. `u16_le(1)`.
3. `L("postfiat-asset-orchard-private-egress-action-v1")`.
4. `L(chain_id)`, `genesis32`, `u32_le(protocol_version)`.
5. `L(pool_id)`, `L("postfiat.privacy.asset-orchard-halo2.v1")`, `L(supported recorded circuit ID)`.
6. Pool domain, anchor.
7. `L(recipient)`, `L(asset_id)`, `u64_le(amount)`, `u64_le(fee)`.
8. `L(policy_id)`, `L(disclosure_hash)`.
9. Nullifier and compressed randomized verification key.
10. `u128_le(asset_tag_lo)`, `u128_le(asset_tag_hi)`.
11. Raw exit-binding hash.

Verify under the public randomized verification key. See `asset_orchard.rs:3366`.

#### Private-primary spend signature

Use the ASCII domain `postfiat.asset_orchard.private_primary_redeem.sighash.v1` for redemption or `postfiat.asset_orchard.private_primary_issue.sighash.v1` for issue. Hash this concatenation once with SHA3-256:

1. Selected domain and `u16_le(1)`.
2. `L(action_schema)`, `L(chain_id)`, `genesis32`, `u32_le(protocol_version)`.
3. `L(pool_id)`, `L(proof_system_id)`, `L(recorded_circuit_id)`.
4. Pool domain, anchor, nullifier and compressed randomized verification key.
5. `L(route_id)`, `L(settlement_asset_id)`, `L(native_nav_asset_id)`.
6. `L(subscriber)`, `L(ethereum_recipient)`, `L(reservation_id)`, `L(subscription_nonce)`.
7. `u64_le(route_epoch)`, `u64_le(policy_epoch)`, `L(policy_hash)`.
8. `u64_le(pricing_nav_epoch)`, `L(pricing_reserve_packet_hash)`.
9. `u64_le(mint_amount_atoms)`, `u64_le(settlement_value_atoms)`, `u64_le(expires_at_height)`.
10. Output commitment.
11. `L(encrypted_output)`, `L(output_validity_action)`.
12. Settlement asset-tag low and high limbs, then native NAV asset-tag low and high limbs, each as little-endian 128-bit integers.
13. Raw expected binding.

The encrypted output contributes decoded bytes. The output-validity action contributes its compact Rust `serde_json::to_vec` serialization, including the defined field order. See `asset_orchard.rs:3425`.

## Which rules are in force

On 3 December 2026 all six `postfiat-wan-devnet-2` validators ran the build named `train-a-r10`. Deposit binding (H) activated at block **2263**. The corrected circuits (S) activated at **2264**. H ties the new note to the burned value. S constrains each range and commitment accumulator across successive circuit rows. The handoff records an archive replay through block 2259 and a separate rehearsal. The pinned repository records **no live deposit, swap or private withdrawal under the new rules**. The handoff predates the wallet and proof-cache changes in #519. It establishes no deployment for them. [Rollout and exercise record][source-1]

No H or S is recorded for any other chain. The repository records no other deployed network and no mainnet. Fixtures choose their own heights. Public submission was off on all six validators on 23 November. That RPC permission is independent of the December consensus activations. [Network status][source-2]

[source-1]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/handoffs/2026-12-04___claude__orchard_fixes_in_force_on_the_live_chain_and_validators_on_train_a_r10.md#L26
[source-2]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/status/network-status.md#L245
[source-3]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L3606
[source-4]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L276
[source-5]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4855
[source-6]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L873
[source-7]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1179
[source-8]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_sinsemilla.rs#L103
[source-9]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs#L186
[source-10]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L836
[source-11]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L447
[source-12]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/core_chain.rs#L458
[source-13]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/shielded_bridge_governance.rs#L1957
[source-14]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L3843
[source-15]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L1101
[source-16]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L2668
[source-17]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/governance_amendment_replay_tests.rs#L611
[source-18]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/rpc_read_summary.rs#L254
[source-19]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/asset_orchard_local_service.rs#L654
[source-20]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/rpc_read_summary_commit_tests.rs#L654
[source-21]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L1510
[source-22]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/shielded_batch_actions.rs#L271
[source-23]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/asset_orchard_local_service.rs#L1546
[source-24]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L372
[source-25]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L3888
[source-26]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L855
[source-27]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L3441
[source-28]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/private-actions.js#L240
[source-29]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/navswap-shielded.js#L1110
[source-30]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-web/src/lib/shielded-navswap.js#L696
[source-31]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/rpc_sdk/src/main.rs#L645
[source-32]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-web/src/lib/shielded-navswap.test.js#L385
[source-33]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/rpc_sdk/src/main.rs#L4285
[source-34]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/transport_cli.rs#L746
[source-35]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/transport_cli.rs#L821
[source-36]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/rpc_cli.rs#L2618
[source-37]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/private_action_rpc.rs#L155
[source-38]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/private_action_rpc.rs#L733
[source-39]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L2856
[source-40]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/admission_snapshot.rs#L305
[source-41]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/archive_bridge_supply.rs#L8
[source-42]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/mempool_admission_pending_view.rs#L701
[source-43]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/types/src/solana_exit.rs#L20
[source-44]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2131
[source-45]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/solana_exit.rs#L1877
[source-46]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/issued_asset_ledger_helpers.rs#L791
[source-47]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L5631
[source-48]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/train_a_regression_tests.rs#L282
[source-49]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/scripts/test-navcoin-private-redeem-output.py#L26
[source-50]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/nav_vault_asset_execution.rs#L5568
[source-51]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/private_action_rpc.rs#L387
[source-52]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/execution/src/b23_facility_revision3_tests.rs#L397
[source-53]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L3321
[source-54]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/python/postfiat_rpc/pq_browser.py#L100
[source-55]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/pq_browser_merge.rs#L7
[source-56]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/examples/orchard_proving_and_batch_budget.rs#L54
[source-57]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_note_encryption.rs#L39
[source-58]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/.github/workflows/rust-ci.yml#L134
[source-59]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/.github/workflows/rust-ci.yml#L172
[source-60]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1270
[source-61]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/docs/status/network-status.md#L244
[source-62]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2136
[source-63]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5137
[source-64]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2322
[source-65]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L787
[source-66]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5154
[source-67]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L3920
[source-68]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5256
[source-69]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2426
[source-70]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5217
[source-71]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L2040
[source-72]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1454
[source-73]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1869
[source-74]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1530
[source-75]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1101
[source-76]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1044
[source-77]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1224
[source-78]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L2411
[source-79]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L878
[source-80]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2498
[source-81]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs#L2729
[source-82]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L1214
[source-83]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L1300
[source-84]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L1163
[source-85]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit.rs#L2240
[source-86]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2703
[source-87]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5276
[source-88]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L1442
[source-89]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L3273
[source-90]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5379
[source-91]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1174
[source-92]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L427
[source-93]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L5511
[source-94]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L3488
[source-95]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L994
[source-96]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1591
[source-97]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1787
[source-98]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2037
[source-99]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_issued_tests.rs#L290
[source-100]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1001
[source-101]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1438
[source-102]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2046
[source-103]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L2245
[source-104]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/main_parts/tests/private_action_pricing_six_validator_tests.rs#L93
[source-105]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L1532
[source-106]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1139
[source-107]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/helpers_orchard_transfer_escrow.rs#L2569
[source-108]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L3542
[source-109]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1401
[source-110]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1316
[source-111]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L1726
[source-112]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1143
[source-113]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L2953
[source-114]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1650
[source-115]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs#L2934
[source-116]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4904
[source-117]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_egress_policy_tests.rs#L96
[source-118]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L3726
[source-119]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1545
[source-120]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard.rs#L5406
[source-121]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_state_application.rs#L1941
[source-122]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_circuit_tests.rs#L289
[source-123]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4127
[source-124]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4241
[source-125]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/helpers_orchard_transfer_escrow.rs#L4359
[source-126]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4300
[source-127]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/execution_actions.rs#L4428
[source-128]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/verify.rs#L1519
[source-129]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/helpers_orchard_transfer_escrow.rs#L4465
[source-130]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L198
[source-131]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L299
[source-132]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L772
[source-133]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L114
[source-134]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy/src/lib.rs#L851
[source-135]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L1051
[source-136]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L1968
[source-137]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/test_private_actions.js
[source-138]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/scripts/verify-vendored-halo2#L34

[source-139]: https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/private-actions.js#L551
