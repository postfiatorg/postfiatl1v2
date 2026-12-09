# Comprehensive Research Request Report — Post Fiat L1v2

> **Document role:** Master deep-research intake specification for Post Fiat L1v2.
> **Date:** 2026-12-09
> **Scope:** Full-chain literature, standards, security-audit, and competitor research request covering every major feature of Post Fiat L1v2 and every technical, economic, and institutional claim in `docs/whitepaper.md`.
> **Downstream outputs:** One comprehensive baseline bibliography plus 14 per-feature research dossiers under `docs/research/literature/<track-slug>.md`, each linked back to its corresponding SuperStructure component manifest.

---

## 1. Purpose and Deep-Research Operating Protocol

Post Fiat L1v2 combines several frontier domains in one Layer-1 stack: proof-verified NAVCoins, confidential multi-asset exchange (Asset-Orchard), hash-based post-quantum private payments (PFSH02 / Binius), authority-validated BFT consensus with trust-graph governance (Consensus v2 + Cobalt), sub-second consensusless payment and swap lanes (FastPay and FastSwap), a two-tier post-quantum key and transport architecture (SLH-DSA + ML-DSA-87 + ML-KEM-1024), keyed authenticated storage (`redb`), SP1 zkVM cross-chain bridges (Ethereum, Base, Arbitrum Nitro, Arc, Solana Alpenglow), shielded perp-venue funding, post-quantum encrypted messaging and overlay networking (`PFNET/1`), on-chain identity/NFTs/WASM custody, and deterministic AI-assisted indexing.

Today, almost all technical evidence cited in the whitepaper and component specs is **project-authored** (internal proofs, code pins, devnet/testnet runs, and internal benchmarks). The purpose of this report is to direct a deep research agent (or a swarm of feature-scoped deep research agents) to assemble the **external academic, standards, security-audit, regulatory, and competitive literature** for every major feature of the chain so that:

1. Every major architectural component has a dedicated external research dossier attached to it on the SuperStructure map.
2. Every whitepaper claim, formula, cryptographic assumption, market-microstructure model, and business-case assumption is cross-checked against peer-reviewed literature, normative standards, and live production comparables.
3. Every known vulnerability class, impossibility result, attack vector, and scaling bound in external literature is explicitly surfaced before mainnet freeze and external audit.

### 1.1 Source Hierarchy and Quality Rubric

Deep research agents executing this report **must** classify every retrieved source into one of four tiers and prioritize Tiers 1–3:

| Tier | Source Category | Examples | Usage Rule |
|---|---|---|---|
| **Tier 1** | Peer-reviewed academic papers & major preprints | CRYPTO, EUROCRYPT, ASIACRYPT, CCS, IEEE S&P, USENIX Security, NDSS, PODC, DISC, SOSP, OSDI, NSDI, AFT, FC, Journal of Finance, QJE, Econometrica, RFS, IACR ePrint, arXiv | Primary authority for security proofs, impossibility bounds, consensus/microstructure models, and cryptographic reductions. |
| **Tier 2** | Normative standards, protocol specs & regulatory guidance | NIST FIPS 203/204/205, SP 800-208, CNSA 2.0, IETF RFCs/CFRG drafts (TLS 1.3, MLS, X-Wing), Zcash ZIPs/Protocol Spec, EIPs/XLS/W3C DIDs, SEC/ESMA/IOSCO/FATF guidance | Primary authority for parameter sizes, wire encodings, compliance perimeters, and interoperability constraints. |
| **Tier 3** | External security audits, postmortems & production engineering specs | Trail of Bits, Zellic, Spearbit, Least Authority, NCC, OpenZeppelin audits; bridge/ZK/BFT postmortems; Canton, Sui, Solana Alpenglow, Zcash, Hyperliquid, Arbitrum Nitro, Circle CCTP/Arc, Ondo/BUIDL docs | Primary authority for real-world failure modes, measured latency/throughput baselines, and competitive architecture deltas. |
| **Tier 4** | High-signal practitioner blogs, research notes & forum threads | Vitalik/EF Research, a16z crypto research, Paradigm, Flashbots, Jump Firedancer, Succinct, Electric Coin Co., Mysticeti/Mysten engineering notes | Permitted for emerging mechanisms and implementation trade-offs; never used alone to substantiate a formal security claim. |

### 1.2 Mandatory Output Format per Retrieved Source

Every source included in the final research outputs **must** contain:

1. **Verified Citation:** Exact title, authors, venue/publisher, publication year, and verifiable identifier (DOI, IACR ePrint ID, arXiv ID, RFC/FIPS/ZIP number, or canonical URL). **Never invent, guess, or extrapolate citations.**
2. **Post Fiat Mapping:** Exact Track ID (`T01`–`T14`), SuperStructure component ID(s), and Whitepaper section(s) (`§1.x`, `§2.x`, `Part 3`).
3. **Core Result / Finding:** 2–4 concise sentences summarizing the theorem, standard, empirical measurement, or incident.
4. **Relationship to Post Fiat L1v2:** Explicitly labeled as one of:
   - `SUPPORTS` (validates a Post Fiat design choice or derivation)
   - `BOUNDS / QUALIFIES` (establishes conditions, assumptions, or parameter ceilings Post Fiat must satisfy)
   - `CHALLENGES / CONTRADICTS` (identifies an attack, impossibility, empirical counterexample, or superior alternative)
   - `COMPARABLE` (direct architectural or commercial benchmark)
5. **Actionable Engineering or Whitepaper Delta:** One concrete takeaway (e.g., parameter check, whitepaper citation/calibration, Lean proof boundary, or audit test case).

---

## 2. Whitepaper Request Matrix

This table maps every section of `docs/whitepaper.md` (covering both the currently published `main` text and the PR `#597` root-key/PQ expansion) to the research tracks in Section 3, including the **specific external-evidence gaps** raised during whitepaper review cycles.

| Whitepaper Section | Core Claims & Mechanisms | Primary Research Tracks | Critical Whitepaper Review Gaps to Close |
|---|---|---|---|
| **Abstract & Scope Table** | Unified NAVCoin + private exchange + authority-validated PQ ledger + dual fast lanes (`FastPay`/`FastSwap`) | All (`T01`–`T14`) | External literature grounding for why bundling these layers beats modular L1 + off-chain fund admin; independent comparables. |
| **§1.1–1.3 NAVCoins, NAV & Supply Perimeter** | Floating-value NAV unit, exact integer rounding directions, dilution identity, primary mint/redeem cash-leg conservation, cross-chain denominator risk | `T01`, `T14` | Fund-accounting literature on NAV calculation errors, gating/redemption runs, and cryptographic supply-denominator binding across chains. |
| **§1.4–1.5 Price vs NAV & Reserve Proofs** | Evidence vs attestation vs computation vs verification; TEE capture (AWS Nitro) + SP1 Groth16 reserve proofs; custodian honesty limits | `T01`, `T09` | Academic Proof-of-Reserve & Proof-of-Liabilities literature; TLSNotary/DECO/TEE oracle trust limits; SP1 zkVM soundness & recursion audits. |
| **§1.6 Private Per-Asset Conservation & Exchange** | Asset-Orchard typed notes (Halo2/Pasta/RedPallas), turnstile cap, atomic two-leg swaps, `orchard-disclose`, separate PFSH02 Binius PQ pool | `T02`, `T03` | ZSA (ZIP 226–228) & turnstile inflation-bug literature; shielded pool deanonymization studies; Privacy Pools / compliant selective disclosure; Binius/hash-based ZK audit maturity. |
| **§1.7 Market Design for Private Exchange** | Kyle (1985) price impact, batch netting residual $\propto 1/\sqrt{n}$, mutual-information bound, optimal batch interval | `T04` | Empirical calibration of Kyle impact, Frequent Batch Auctions (Budish-Cramton-Shim), dark pool crossing (Zhu), encrypted-mempool & batch-DEX literature (Penumbra, CoW). |
| **§1.8–1.9 Authority Validators & Cobalt Governance** | Known validators, fixed supply (100B PFT), fee burn, zero subsidy, free-riding, Consensus v2 prepare/precommit lock, Cobalt trust-graph ratification & quorum intersection, Lean 4 safety | `T05` | XRPL UNL/Cobalt & Stellar SCP fork/liveness proofs; non-subsidized BFT validator incentive literature; HotStuff/Simplex/Tendermint liveness vs safety verification in Lean 4 / TLA+. |
| **§1.10 Settlement Lanes & PQ Network Discipline** | Consensusless FastPay & FastSwap, omission veto, recovery, compact votes, two-tier SLH-DSA/ML-DSA-87 + ML-KEM-1024, verification-unit budgets, 7→25 validator scaling | `T06`, `T07`, `T08` | FastPay/Astro/Sui Lutris/Mysticeti literature; PQ signature bloat & aggregation research (LaBRADOR, LeanSig, STARK-agg); WAN BFT latency decomposition toward ≤1.5 s global finality. |
| **§1.11 AI-Assisted Governance & Indexing** | Bit-exact deterministic LLM replay (Qwen 3.8 / GPU), verifiable AI-scored indices, options TEE indices | `T13` | Deterministic GPU/LLM inference literature (floating-point non-associativity, batch invariance), zkML/opML/TEE-ML security comparisons, AI index governance risks. |
| **§1.12 & Part 3 PQ Coverage & Parameter Schedule** | FIPS 203/204/205 exact sizes, ML-DSA/SLH-DSA/ML-KEM boundaries, classical Orchard vs PQ pool boundary, commit-pinned evidence table | `T03`, `T07`, `T09` | Harvest-now-decrypt-later timelines, CNSA 2.0 mandates, Zcash PQ migration proposals, quantum risk to classical Halo2/Groth16 proofs vs commitments. |
| **Part 2 (§§2.1–2.8) Business Case & Risks** | Buy-side entry, issuer economics (55 bps spread / $18M break-even), product line (perps, options, ultrashort), legal wrapper/eligibility, why a dedicated L1, risk disclosure | `T10`, `T12`, `T14` | Quantified TradFi fund-admin/TA/custody cost benchmarks; named competitor matrix (Canton, BUIDL/Securitize, Ondo, XRPL, Kinexys, Provenance); US SEC / MiCA / FATF rules for shielded fund tokens. |

---

## 3. Feature-by-Feature Deep Research Tracks

Each track below defines a self-contained research brief corresponding to a major Post Fiat L1v2 capability. Each track is designed to produce a standalone research dossier under `docs/research/literature/` and attach directly to its listed SuperStructure components.

---

### Track T01 — NAVCoins, Verifiable NAV Accounting & Reserve-Proof Systems

- **SuperStructure components:** `navcoin`, `bridge-core`
- **Whitepaper coverage:** `§1.1`, `§1.2`, `§1.3`, `§1.4`, `§1.5`, `§2.1`–`§2.5`
- **Target feature research doc:** `docs/research/literature/navcoin-and-reserve-proofs.md`
- **L1v2 current design:** Floating-value NAV units whose NAV epochs require on-chain verification of SP1 Groth16 reserve proofs before finalizing; TEE-captured brokerage/exchange state (e.g., AWS Nitro Enclave Schwab capture for `B24`) and EVM/DeFi EIP-1186 storage-proof + perp-venue reserve proofs (e.g., StakeHub/Felix/Hyperliquid for `BMNRC`); deterministic rounding favoring vault solvency; fail-closed redemption under stale or invalid proofs; optional deterministic fee schedules (`NavFeeSchedule`).
- **Core research questions:**
  1. What are the canonical academic constructions and impossibility results for **Proof of Reserve (PoR)** and **Proof of Liabilities (PoL)**, and where do cryptographic proofs fundamentally stop (undisclosed liabilities, off-balance-sheet encumbrances, custodian collusion, rehypothecation)?
  2. What is the security literature on **TEE-attested web/TLS data** (AWS Nitro Enclaves, Intel TDX/SGX, DECO, TLSNotary, zkTLS/Proxy-TLS, Town Crier), including attestation-chain trust, key-extraction/side-channel attacks, certificate revocation, and replay freshness?
  3. What is the current audit and cryptographic literature on **SP1 zkVM** (Plonky3 STARK wrapped in Groth16/PLONK), including sound-recursion bugs, under-constrained precompile vulnerabilities, and verifier-key upgradeability risks?
  4. How does financial and regulatory literature analyze **NAV calculation integrity, swing pricing, dilution protection, redemption gating, and fail-closed halts** in open-ended funds, ETFs, and tokenized money-market/credit funds?
  5. What mechanisms exist in academic or industry literature for **cryptographic cross-chain supply-denominator binding** (preventing a multi-chain issuer from double-counting reserves across chains)?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Academic:* Dagher et al. (2015) *Provisions: Privacy-preserving Proofs of Solvency for Bitcoin Exchanges* (CCS); Chalkias et al. (2020/2023) *DAPOL+*; Zhang et al. (2016) *Town Crier* (CCS); Zhang et al. (2020) *DECO* (CCS); Ji et al. / TLSNotary & zkTLS protocol papers; academic analyses of ETF primary-market arbitrage and open-end fund redemption runs (Chen-Goldstein-Jiang 2010 JFE; Goldstein-Jiang-Ng 2017 JFE).
  - *Standards & Audits:* AWS Nitro Enclaves cryptographic attestation specification; Succinct SP1 architecture & external security audits (Veridise, Spearbit, Zellic, Cantina); AICPA/PCAOB digital-asset proof-of-reserve assurance guidance.
  - *Comparables:* Chainlink Proof of Reserve, BlackRock BUIDL / Securitize, Franklin Templeton BENJI, Ondo OUSG/USDY, Centrifuge, Superstate, Canton Network tokenized fund architectures.
- **Adversarial counter-evidence to hunt for:** Known PoR failures (FTX/Armanino/Mazars postmortems), TEE attestation bypasses or enclave side channels, zkVM soundness/under-constraint disclosures, and multi-chain NAV/supply desynchronization incidents.

---

### Track T02 — Confidential Multi-Asset Exchange (Asset-Orchard, Turnstiles & Selective Disclosure)

- **SuperStructure components:** `orchard`
- **Whitepaper coverage:** `§1.6`, `§2.6`
- **Target feature research doc:** `docs/research/literature/asset-orchard-and-confidential-exchange.md`
- **L1v2 current design:** Typed-asset extension of Zcash Orchard using Halo 2 over Pasta curves, RedPallas spend authorization, Poseidon commitments/Merkle tree, atomic two-leg shielded swaps, transparent per-asset value-balance turnstiles (reject-on-underflow), and local selective disclosure (`orchard-disclose` / `orchard-disclosure-verify`). Open scope: shielded batch matcher and enforcing transfer eligibility across shielded hops.
- **Core research questions:**
  1. How does Post Fiat's Asset-Orchard compare against **Zcash Shielded Assets (ZSA — ZIP 226, 227, 228)**, **Penumbra**, **Namada (MASP)**, **Aztec**, and **Canton/Daml privacy** on typed value-balance commitments, split-asset swaps, and turnstile enforcement?
  2. What are the proven security properties and known failure modes of **Halo 2 (IPA/PLONKish)**, **Pasta curves**, **Poseidon/Sinsemilla hashes**, and **RedPallas**?
  3. What does empirical deanonymization literature show about **shielded-pool privacy leakage** (ingress/egress amount matching, timing correlation, fixed-quote fingerprinting, round-trip heuristics, memo/metadata leakage)?
  4. What are the state-of-the-art designs for **selective disclosure, viewing keys, and compliant shielded transfers** (association-set proofs / Privacy Pools, zero-knowledge KYC / non-revocation credentials, programmable transfer restrictions inside shielded pools)?
  5. What lessons come from the **Zcash Sprout (BCTV14) counterfeit-inflation bug** and subsequent turnstile monitoring designs regarding undetectable soundness-bug inflation?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Academic:* Ben-Sasson et al. (2014) *Zerocash*; Bowe-Grigg-Hopwood (2019) *Recursive Proof Composition without a Trusted Setup (Halo)*; Kappos et al. (2018) *An Empirical Analysis of Anonymity in Zcash* (USENIX); Quesnelle (2017) *On the Linkability of Zcash Transactions*; Biryukov & Feher (2019); Buterin et al. (2023) *Blockchain Privacy and Regulatory Compliance: Towards a Practical Equilibrium (Privacy Pools)*.
  - *Standards & Audits:* Zcash Protocol Specification (Orchard), ZIP 224/225/226/227/228, NCC / Trail of Bits / Least Authority Zcash & Halo 2 audits, Zcash Sprout CVE-2019-7167 postmortem.
  - *Comparables:* Zcash Orchard/ZSA, Namada MASP, Penumbra, Aztec Network, Railgun PPOI, Canton sub-transaction privacy.
- **Adversarial counter-evidence to hunt for:** Soundness bugs in Halo 2 / PLONKish custom gates (Frozen Heart / Fiat-Shamir transcript omissions, under-constrained lookups), algebraic attacks on reduced-round Poseidon, and regulatory enforcement actions against non-compliant shielded pools.

---

### Track T03 — Post-Quantum Private Payments (PFSH02 / Hash-Based Binius ZK Pool)

- **SuperStructure components:** `pq-privacy`
- **Whitepaper coverage:** `§1.6`, `§1.12`, `Part 3`
- **Target feature research doc:** `docs/research/literature/pq-private-payments-binius.md`
- **L1v2 current design:** Hash-based Binius single-asset post-quantum private-payment pool using ML-KEM-1024 encrypted note envelopes and ML-DSA spend authorization (currently rehearsal-gated with 20-byte exits and no external cryptographic audit).
- **Core research questions:**
  1. What is the cryptographic security status, proof-size/prover-time frontier, and proximity-gap soundness literature for **Binius** (binary-tower fields + Brakedown/FRI), **WHIR / STIR / FRI**, **Ligero / Ligetron**, and **Plonky3** as post-quantum SNARK/STARK backends for client-side private payments?
  2. How do **hash-based PQ private payment schemes** compare against **lattice-based schemes** (MatRiCT, MatRiCT+, LACT+, RingCT 3.0, Greyhound/LaBRADOR) on proof size, client proving time (desktop/mobile/WASM), verification cost, and assumption maturity?
  3. What is the exact **quantum threat model for shielded pools** — specifically, why do hiding commitments + nullifiers face different quantum risks (harvest-now-decrypt-later on viewing/note encryption vs forging Groth16/Halo2 soundness proofs with Shor's algorithm to mint infinite supply)?
  4. How are **Zcash (Tachyon / PQ-Orchard proposals)**, **Ethereum**, and **Monero (FCMP++ / PQ discussions)** approaching post-quantum migration of existing shielded pools without breaking fungibility or turnstiles?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Academic:* Diamond & Posen (2023/2024) *Succinct Arguments over Towers of Binary Fields (Binius)* and *Polylogarithmic Proofs for Multilinears over Binary Towers*; Arnon et al. (2024) *STIR* & *WHIR*; Ames et al. (2017) *Ligero*; Golovnev et al. (2021) *Brakedown*; Esgin et al. (2019/2021) *MatRiCT / MatRiCT+*; Lai et al. *LACT+*; Beullens & Seiler *LaBRADOR*; Hopwood / Bowe / Str4d Zcash post-quantum & Tachyon notes.
  - *Standards & Audits:* NIST FIPS 203 (ML-KEM) IND-CCA2 & Fujisaki-Okamoto transform nuances; formal analyses of hash-based SNARK proximity gaps (BCIKS 2020, Ben-Sasson et al. ethSTARK).
- **Adversarial counter-evidence to hunt for:** Soundness bugs or conjecture-strength debates around FRI/STIR/Binius beyond the Johnson bound, large proof-size DoS vectors on L1 blocks, and WASM memory/latency cliffs for browser-side Binius proving.

---

### Track T04 — Market Microstructure for Private Exchange (Batch Auctions, Kyle Impact & Netting)

- **SuperStructure components:** `dex`, `orchard`, `fastswap`
- **Whitepaper coverage:** `§1.7`, `§2.3`, `§2.5`
- **Target feature research doc:** `docs/research/literature/private-exchange-market-microstructure.md`
- **L1v2 current design:** XRPL-style deterministic on-chain CLOB DEX (`dex`), bilateral prefunded `FastSwap`, Asset-Orchard confidential swaps, and a whitepaper theoretical model (Kyle 1985 price impact, CLT netting residual $\propto 1/\sqrt{n}$, mutual-information bound, optimal batch auction length) motivating a future shielded batch matcher.
- **Core research questions:**
  1. What empirical and theoretical finance literature validates or qualifies **Frequent Batch Auctions (FBAs)**, **Kyle (1985) price impact**, and **dark-pool crossing / netting** for institutional FX, credit, and ETF/fund secondary trading?
  2. When order sizes are **heavy-tailed** (power-law institutional blocks rather than exponential/Gaussian assumptions in Whitepaper §1.7), how does the netting residual $\mathbb{E}|N|/\mathbb{E}[G]$ actually behave, and when does crossing break down?
  3. What are the leading blockchain mechanisms for **MEV-resistant / sealed-bid batch auctions** (CoW Swap / Gnosis Batch Auctions, Penumbra sealed-input batch swaps, Shutter/threshold-encrypted mempools, TEE-based block/batch builders like Flashbots SUAVE/BuilderNet), and what are their collusion/censoring failure modes?
  4. What does the literature on **Loss-Versus-Rebalancing (LVR)**, toxic flow, and adverse selection say about market-making spreads and break-even volume for thinly traded institutional NAVCoins?
  5. What fairness and determinism guarantees (and known attacks) apply to **XRPL-style order-book matching and auto-bridging**?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Academic:* Kyle (1985) *Continuous Auctions and Insider Trading* (Econometrica); Budish, Cramton & Shim (2015) *The High-Frequency Trading Arms Race: Frequent Batch Auctions as a Market Design Response* (QJE); Zhu (2014) *Do Dark Pools Harm Price Discovery?* (RFS); Duffie & Zhu (2017) *Size Discovery*; Milionis et al. (2022) *Automated Market Making and Loss-Versus-Rebalancing*; Daian et al. (2020) *Flash Boys 2.0* (IEEE S&P); Chitra / Angeris / Evans batch-auction & MEV papers.
  - *Comparables:* CoW Protocol, Penumbra DEX, UniswapX / RFQ systems, XRPL DEX, FXall / LMAX / CLS institutional FX netting.
- **Adversarial counter-evidence to hunt for:** Information leakage from partial fills / clearing-price publication, sniping / last-look timing attacks at batch boundaries, and dark-pool adverse selection when informed flow dominates small pools.

---

### Track T05 — Authority-Validated BFT Consensus, Cobalt Governance & Formal Verification

- **SuperStructure components:** `consensus`, `mempool-and-ordering`, `formal-proofs`
- **Whitepaper coverage:** `§1.8`, `§1.9`, `Part 3`
- **Target feature research doc:** `docs/research/literature/consensus-cobalt-and-formal-verification.md`
- **L1v2 current design:** Two-phase prepare/precommit/timeout BFT (`Consensus v2`) with quorum certificates and view-change locks; authority-validated fleet (currently up to 7 active validators, scaling target 16–25+); zero validator block subsidy with fee burn; dual governance paths (genesis-fixed SLH-DSA root council and Cobalt trust-graph ratification with RBC/ABBA/MVBA and cover extraction); machine-checked Lean 4 safety models (500+ theorems across 5 packages on `main`/open PRs, liveness formally unproved).
- **Core research questions:**
  1. How does Post Fiat's **Consensus v2** (prepare/precommit/timeout QC with strict locks) compare against **Tendermint/CometBFT**, **HotStuff / HotStuff-2**, **Jolteon/Ditto**, **Simplex**, **Autobahn**, and **Solana Alpenglow (Votor/Rotor)** on round complexity, optimistic responsiveness, view-change overhead, and tail latency under partial synchrony?
  2. What does the formal literature on **Ripple/XRPL UNL, Cobalt (MacBrough 2018), and Stellar SCP (Mazieres 2015)** prove about **asymmetric quorum intersection**, minimum overlap thresholds ($>60\%$ / $>80\%$ / $90\%$), fork scenarios under heterogeneous UNLs, and liveness stalls during validator-set transitions?
  3. What is the economic and game-theoretic literature on **authority-validated / non-subsidized validator sets** (XRPL, Stellar, POA/IBFT consortium networks) — specifically free-riding, operator concentration, governance capture, and non-monetary incentive alignment (reputation, settlement-rail access, issuer/institution hosting)?
  4. What are the state-of-the-art methodologies and limitations for **machine-checked verification of BFT protocols** in **Lean 4, TLA+/Apalache, Isabelle/HOL, and Coq/Rocq** (e.g., Velisarios, IronFleet, Disel, Tendermint/HotStuff formalizations), especially **bridging the Rust-implementation-to-Lean-model correspondence gap** and proving **liveness under partial synchrony (GST)**?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Academic:* Castro & Liskov (1999) *PBFT*; Buchman et al. (2018) *The latest gossip on BFT consensus (Tendermint)*; Yin et al. (2019) *HotStuff* (PODC) & Malkhi-Nayak (2023) *HotStuff-2*; Chan & Pass (2023) *Simplex Consensus*; Gelashvili et al. (2022) *Jolteon and Ditto*; Giridharan et al. (2024) *Autobahn*; MacBrough (2018) *Cobalt: BFT Governance in Open Networks*; Chase & MacBrough (2018) *Analysis of the XRP Ledger Consensus Protocol*; Amores-Sesar et al. (2020) *Security Analysis of Ripple Consensus*; Mazieres (2015) *Stellar Consensus Protocol*; Miller et al. (2016) *HoneyBadgerBFT*; Guo et al. (2020) *Dumbo*; Hawblitzel et al. (2015) *IronFleet*; Rahli et al. (2018) *Velisarios*.
  - *Comparables:* XRPL, Stellar, CometBFT, Sui Mysticeti, Solana Alpenglow, Aptos Jolteon, Canton Synchronizer BFT.
- **Adversarial counter-evidence to hunt for:** Known XRPL/Cobalt safety/liveness counterexamples (Amores-Sesar et al.), HotStuff/Tendermint view-change livelock bugs, equivocation under mid-epoch reconfiguration, and cases where formal models passed while Rust/Go implementations diverged.

---

### Track T06 — Sub-Second Consensusless Fast Lanes (FastPay & FastSwap)

- **SuperStructure components:** `fastpay`, `fastswap`
- **Whitepaper coverage:** `§1.10`, `Part 3`
- **Target feature research doc:** `docs/research/literature/fastpay-and-fastswap-lanes.md`
- **L1v2 current design:** Consensusless single-owner payment lane (`FastPay`, finalized by quorum durable apply acknowledgements) and two-owner prefunded atomic swap lane (`FastSwap`, terminating in a `Confirm` effects quorum certificate) executing off the block critical path and anchoring/checkpointing back into Consensus v2 blocks, with omission-veto recovery and compact recovery filings sized for 25-validator committees under ML-DSA-87.
- **Core research questions:**
  1. What are the exact safety, liveness, equivocation-recovery, and reconfiguration bounds established in **FastPay (Baudet-Danezis-Sonnino 2020)**, **Astro (Guerraoui et al. 2019)**, **Sui Lutris (Blackshear et al. 2023)**, and **Sui Mysticeti (Babel et al. 2024)**?
  2. Why did Sui ultimately evolve from pure FastPay-style Byzantine Consistent Broadcast toward **Mysticeti / fast-path DAG consensus** — and under what validator counts, network conditions, and signature sizes does a separate FastPay/FastSwap lane still win over fast BFT?
  3. What is the literature on **multi-owner / two-party consensusless atomic swaps** (locking, livelock/griefing by a non-cooperating counterparty, timeout/cancel recovery races, omission vetoes, and safe checkpoint anchoring)?
  4. How do **epoch reconfiguration, mid-epoch committee changes, and epoch-fence/reveal pruning** work safely in consensusless certificate systems without stalling in-flight payments or allowing double-spend across epoch boundaries?
  5. How does **post-quantum certificate size** (ML-DSA-87 signatures at ~3.3 KB–4.6 KB each vs 64 B Ed25519) change the bandwidth, recovery-filing size, and maximum committee size of FastPay/FastSwap?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Academic:* Baudet, Danezis & Sonnino (2020) *FastPay: High-Performance Byzantine Fault Tolerant Settlement* (AFT); Guerraoui et al. (2019) *The Consensus Number of a Cryptocurrency* (PODC) & Collins et al. (2020) *Online Payments by Merely Broadcasting Messages (Astro)* (DSN); Blackshear et al. (2023) *Sui Lutris: A Blockchain Combining Broadcast and Consensus*; Babel et al. (2024) *Mysticeti: Reaching the Latency Limits with Uncertified DAGs*; Sonnino et al. *Zef* (anonymous FastPay).
  - *Comparables:* Sui Fast Path & Mysticeti, Linera microchains, Aptos Block-STM + Quorum Store, payment-channel/hub architectures (Lightning/Ark).
- **Adversarial counter-evidence to hunt for:** Equivocation-lock griefing attacks on FastPay accounts, two-owner swap deadlock/free-option attacks in FastSwap, cross-epoch replay bugs, and recovery-certificate bloat under large validator committees.

---

### Track T07 — Post-Quantum Cryptography, Two-Tier Keys & Authenticated Network Transport

- **SuperStructure components:** `signatures`, `networking`, `validator-service`
- **Whitepaper coverage:** `§1.10`, `§1.12`, `Part 3`
- **Target feature research doc:** `docs/research/literature/pq-cryptography-and-transport.md`
- **L1v2 current design:** Two-tier account and validator key hierarchy (`SLH-DSA-SHAKE-256s` root/governance keys + `ML-DSA-87` operational/vote keys, plus legacy `ML-DSA-65` support); `ML-KEM-1024` authenticated peer transport with persistent validator sessions and `ML-DSA-87` vote-key session hello (`#630`/`#632`, reducing session setup from `9.9 s` to `0.75 s` and hello payload from `62 KB` to `16.8 KB`); isolated Unix-socket signer daemon with double-sign guard; explicit verification-unit and block byte budgets.
- **Core research questions:**
  1. What are the exact security margins, side-channel risks, fault-attack surfaces, and performance benchmarks of **NIST FIPS 203 (ML-KEM-1024)**, **FIPS 204 (ML-DSA-87 / ML-DSA-65)**, and **FIPS 205 (SLH-DSA-SHAKE-256s/f)** (including AVX2/NEON SIMD and NTT acceleration)?
  2. What does the **CNSA 2.0** (NSA/NIST) transition schedule and enterprise/institutional cryptography guidance actually require for digital signatures, KEMs, and symmetric primitives (SHA-384/SHA3-384, AES-256) between 2025 and 2035?
  3. What is the frontier research on **post-quantum signature aggregation and compression for BFT quorum certificates** (LaBRADOR, Chipmunk, Falcon/FN-DSA, XMSS/LeanSig / Ethereum Beacon Chain PQ roadmap, STARK/SNARK-aggregated ML-DSA or hash-based votes) to break the $O(n \cdot 4.6\text{ KB})$ certificate-size wall beyond 25–100 validators?
  4. What are the best practices and formal security analyses for **post-quantum authenticated transport** (PQ-TLS 1.3, PQ-Noise, **X-Wing** hybrid ML-KEM-768/1024 + X25519 KEM, session resumption, rekeying, forward secrecy, and DoS/CPU-exhaustion puzzles against expensive handshake floods)?
  5. What are the production architecture patterns and failure modes for **isolated validator signers and slashing-protection databases** (HSMs, YubiHSM/PKCS#11 PQ readiness, Horcrux/threshold signers, Web3Signer, Unix-socket IPC latency & crash recovery)?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Standards:* NIST FIPS 203 (ML-KEM), FIPS 204 (ML-DSA), FIPS 205 (SLH-DSA), NIST SP 800-208, NSA CNSA 2.0 Advisory, IETF CFRG `draft-connolly-cfrg-xwing-kem`, IETF TLS PQ hybrid drafts.
  - *Academic:* Ducas et al. *CRYSTALS-Dilithium*; Bos et al. *CRYSTALS-Kyber*; Bernstein et al. *SPHINCS+*; Beullens & Seiler *LaBRADOR*; Boneh & Kim *Threshold/Aggregate PQ signatures*; Drake / EF Research *Lean Consensus / PQ Beacon Chain (LeanSig / XMSS aggregation)*; Dowling et al. PQ-Noise / PQ-TLS security analyses.
  - *Comparables:* QRL, Algorand Falcon state proofs, Ethereum PQ consensus roadmap, PQ-TLS deployments (Cloudflare/Chrome/AWS).
- **Adversarial counter-evidence to hunt for:** Timing/cache side-channel exploits in Rust/C ML-DSA/ML-KEM implementations (e.g., KyberSlash), SLH-DSA signing-latency DoS, malformed-public-key / re-encapsulation attacks in KEM handshakes, and deterministic-vs-hedged signing nonce/fault attacks.

---

### Track T08 — Keyed Ledger Storage, Deterministic Execution & Global 1.5s Finality Engineering

- **SuperStructure components:** `ledger-state`, `execution-and-state`, `validator-service`, `release-and-ops`
- **Whitepaper coverage:** `§1.10`, Priorities `#1` and `#2`
- **Target feature research doc:** `docs/research/literature/storage-execution-and-global-latency.md`
- **L1v2 current design:** Keyed state engine backed by `redb` (compact Tag 55/56 encoding) with incremental Merkle commitment; deterministic transparent transaction envelope; measured 6-machine WAN round time across NYC, Amsterdam, and Singapore improved from `14.3 s` to `5.59 s` (`#630`/`#632`), where WAN wire RTT is only `~0.5 s` and local CPU/storage (`certificate_check 1.95 s`, voter local work `~2.44 s`, `proposal 0.68 s`, `local_apply 0.56 s`) dominates the remaining budget toward a `≤1.5 s` global finality target.
- **Core research questions:**
  1. How do modern high-performance blockchain authenticated storage engines — **Jellyfish Merkle Tree (Aptos/Sui)**, **QMDB (LayerZero)**, **MonadDb (async io_uring)**, **SeiDB**, **Firewood (Avalanche)**, **Erigon/Reth MDBX**, and **Verkle/Binary State Trees (Ethereum)** — eliminate state-clone, write-amplification, `fsync`, and $O(\text{ledger size})$ commitment bottlenecks?
  2. What are the known write-amplification, page-cache, and `fsync` latency characteristics of **copy-on-write B-tree embedded databases (`redb`, LMDB, MDBX)** vs **LSM-trees (RocksDB, Pebble)** under high-frequency BFT commit loops?
  3. What systems-engineering techniques bring **geo-distributed BFT block finality close to the 2×–3× WAN RTT physical floor (~0.8 s–1.5 s globally)** — specifically optimistic/pipelined proposal execution, parallel signature verification, avoiding redundant re-execution across prepare/precommit/certificate checks, compact binary wire framing vs JSON/serde, and read-replica separation?
  4. What is the literature on **deterministic state-machine execution, parallel transaction execution (Block-STM, Sealevel, Sui owned-object parallelism)**, and **fast state-sync / snapshot verification** for catching up lagging validators?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Academic & Systems:* Gao et al. (2021) *Jellyfish Merkle Tree*; LayerZero (2025) *QMDB: Quick Merkle Database*; Gelashvili et al. (2022) *Block-STM* (PPoPP); Yakovenko / Firedancer execution & QUIC/Turbine networking docs; Alpenglow (2025) global WAN latency papers; Reth/Erigon storage architecture specs; `redb` ACID COW B-tree design & benchmarks.
  - *Comparables:* Solana (Alpenglow/Firedancer), Sui (Mysticeti), Aptos, Monad, Sei v2, Hyperliquid HyperBFT, Avalanche Snowman/Firewood.
- **Adversarial counter-evidence to hunt for:** State-bloat DoS vectors (merkle-depth amplification, dust account attacks), nondeterminism bugs across Rust/OS/floating-point/HashMap ordering, crash-consistency failures when relaxing `fsync` durability, and performance cliffs when moving from empty blocks to sustained non-empty TPS under real signer IPC.

---

### Track T09 — Cross-Chain Trustless Bridges (Ethereum, Base, Arbitrum Nitro, Arc & Solana Alpenglow)

- **SuperStructure components:** `bridge-core`, `pfusdc-bridge`, `pft-token-bridge`, `solana-bridge`
- **Whitepaper coverage:** `Abstract`, `Part 3`
- **Target feature research doc:** `docs/research/literature/cross-chain-trustless-bridges.md`
- **L1v2 current design:** Shared bridge verification and accounting state machines (`bridge-core`) using SP1 zkVM guest programs; `pfUSDC` ingress/egress across Ethereum, Arbitrum Nitro (`SendRoot` conformance), Circle Arc (Tier-4 trustless bridge), and Solana (`PFSOLRC2` 32-byte receipts + Alpenglow finality ingress); `PFT` ERC-20 Base bridge (genesis ingress + Phase 3 export); strict supply-conservation checker and Lean 4 bridge finality models.
- **Core research questions:**
  1. What are the exact **security models, trust assumptions, and liveness/finality windows** of light-client and ZK-proven bridges across:
     - **Ethereum** (Beacon Chain Sync Committee 512-validator subset vs full Casper FFG finality + EIP-1186 Merkle-Patricia proofs),
     - **Arbitrum Nitro / Base (OP Stack)** (L1-posted `SendRoot` / output-root settlement vs 7-day challenge windows vs BoLD / Stage 1–2 rollup escape hatches),
     - **Solana** (Tower BFT vs **Alpenglow** Votor/Rotor deterministic finality certificates and account-state proofs),
     - **Circle CCTP / Arc** (attestation vs trustless settlement)?
  2. What are the **root-cause taxonomies of major cross-chain bridge exploits** (Wormhole, Ronin, Nomad, Harmony, Poly Network, BNB Token Hub, Multichain) and which exact invariant classes (conservation, replay/domain separation, receipt-hash collision, light-client header spoofing, reorg/finality downgrade, refund/exit race conditions) must be audited and formally proved?
  3. How do competing ZK bridge architectures (**Succinct SP1 Helios / Blobstream**, **Polyhedra zkBridge**, **Union**, **Polymer**, **Herodotus**) minimize proving cost and latency while avoiding sync-committee economic-security weaknesses?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Academic:* Xie et al. (2022) *zkBridge: Trustless Cross-chain Bridges Made Practical* (CCS); Zamyatin et al. (2021) *SoK: Communication Across Distributed Ledgers* (FC); Lee et al. (2023) *SoK: Not Quite Water Under the Bridge: Review of Cross-Chain Bridge Hacks*; Ethereum Altair Sync Committee security analyses (vitalik/EF Research, Succinct Helios docs); Arbitrum BoLD paper; Solana Alpenglow whitepaper (Anza 2025).
  - *Standards & Audits:* EIP-1186, L2BEAT Risk Framework (Stage 0/1/2), Circle CCTP v2 & Arc documentation, Zellic / Trail of Bits / Spearbit bridge audit reports.
- **Adversarial counter-evidence to hunt for:** Sync-committee bribery/slashing gaps on Ethereum (since sync committee validators are not economically slashed like full Casper FFG), L2 reorg/sequencer-downtime risks prior to L1 finalization, Solana fork-choice/vote-equivocation edge cases, and bridge exit-refund double-claim bugs.

---

### Track T10 — Shielded Perp-Venue Funding & External Trading-Venue Integration

- **SuperStructure components:** `shielded-funding`, `navcoin`
- **Whitepaper coverage:** `§2.4`, `Part 3`
- **Target feature research doc:** `docs/research/literature/shielded-perp-venue-funding.md`
- **L1v2 current design:** Shielded perp-venue funding pipeline targeting Hyperliquid (including HIP-3 / spot-perp venues used in `BMNRC`) and Lighter, ETH-first, with configurable denominations and relay privacy hardening so traders or NAVCoin vaults can fund margin accounts without linking on-chain identity to trading positions.
- **Core research questions:**
  1. What are the exact **architecture, deposit/bridge finality, margin, liquidation, and oracle mechanics** of **Hyperliquid** (HyperCore / HyperEVM / Arbitrum bridge / HIP-3 builder-deployed perps) and **Lighter** (ZK rollup order-book perp DEX)?
  2. What does privacy literature say about **configurable-denomination vs fixed-denomination mixing/funding** (Tornado Cash anonymity-set analysis, Zcash/Railgun relay correlation, timing-window and gas-funding deanonymization attacks)?
  3. How do institutional buy-side desks evaluate **prime-brokerage privacy, liquidation-hunting risk (visible on-chain margin positions), and counterparty/smart-contract risk** on on-chain perp venues?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Academic:* Wang et al. (2023) *Zero-Knowledge Privacy & Tornado Cash Deanonymization*; Nadler & Schär (2023) *Tornado Cash and Blockchain Privacy*; perp-DEX funding-rate & liquidation-cascade papers (Ackerer et al. 2024; He et al. 2022 *Fundamentals of Perpetual Futures*).
  - *Comparables & Specs:* Hyperliquid technical docs & HIP-3 specification, Lighter ZK-perp architecture & audits, dYdX v4, Paradex, Hibachi.
- **Adversarial counter-evidence to hunt for:** Hyperliquid JELLY / ADL / vault-bridge centralization incidents, relay front-running or timing correlation linking shielded egress to perp-account margin calls, and bridge-pause risk stranding collateral during volatility spikes.

---

### Track T11 — Post-Quantum Messaging Protocol, Closed Internet Overlay (`PFNET/1`) & Local Privacy

- **SuperStructure components:** `message-protocol`, `closed-internet`, `pq-privacy`
- **Whitepaper coverage:** Related ecosystem architecture (`pf.msg.v1` / `pf.ptr`, `PFNET/1`, Task Node PQ docs)
- **Target feature research doc:** `docs/research/literature/pq-messaging-and-pfnet-overlay.md`
- **L1v2 current design:** On-chain/IPFS hybrid post-quantum messaging (`pf.msg.v1`, `pf.ptr` v5 raw CIDv1 pointers, X-Wing hybrid KEM key wrapping, encrypted context/document/prompt storage in Task Node); `PFNET/1` Closed Internet specification (post-quantum overlay connectivity with L1-anchored roots verified off-chain by edge gateways — design spec only).
- **Core research questions:**
  1. How does Post Fiat's `pf.msg.v1` / X-Wing / IPFS-pointer design compare against **Signal PQXDH & SPQR (PQ Double Ratchet)**, **IETF MLS (RFC 9420 + PQ ciphersuites)**, **Nostr (NIP-17/44/59)**, and **XMTP** on forward secrecy, post-compromise security (PCS), metadata protection, multi-device sync, and group messaging?
  2. What are the privacy and availability failure modes of **IPFS / CIDv1 content-addressed ciphertext storage** (DHT lookup correlation, pinning persistence, gateway logging, ciphertext-size traffic analysis)?
  3. How does **`PFNET/1`** (L1-anchored identity roots verified off-chain by edge gateways) compare against **WireGuard / Tailscale (DERP + Noise)**, **SCION**, **Tor**, **Nym Mixnet**, and **Cloudflare Zero Trust / SPIFFE-SPIRE** on PQ handshake cost, revocation latency, NAT traversal, and traffic-analysis resistance?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Academic & Standards:* Signal *PQXDH* (2023) & *SPQR* (2024–2025) specs + Bhargavan et al. formal verification; IETF RFC 9420 (MLS); Connolly et al. *X-Wing*; Donenfeld (2017) *WireGuard* (NDSS) & Rosenpass (PQ WireGuard); Diaz et al. *Nym Mixnet*; Perrig et al. *SCION*; Balduf et al. IPFS privacy/measurement papers (IMC/CCS).
  - *Comparables:* Signal, Matrix/MLS, XMTP, Nostr, Tailscale/Headscale, WireGuard + Rosenpass, Nym, SCION.
- **Adversarial counter-evidence to hunt for:** Lack of forward secrecy / PCS in static KEM-wrapped envelopes (if long-term decryption keys leak), IPFS DHT scraping linking CID requests to IP addresses, and revocation lag in off-chain cached L1 roots.

---

### Track T12 — On-Chain Identity, Selective KYC, NFTs & Post-Quantum Wallet Custody

- **SuperStructure components:** `identity`, `nft`, `wallet`, `wallet-proxy`
- **Whitepaper coverage:** `§2.6`, `Part 3`, Priorities `#4`, `#6`, `#8`
- **Target feature research doc:** `docs/research/literature/identity-nfts-and-pq-wallet-custody.md`
- **L1v2 current design:** On-chain identity flag pipeline (`did:pftl`, `identity_set`, Nostr NIP-05 binding, optional KYC & trust lines); native NFT escrow and offer execution (migrated profile/ZOZ NFTs); browser/extension/WASM post-quantum wallet (encrypted local vault, WASM signing & verification, exact integer amounts, FastPay-first UX) behind `wallet-proxy` (HTTP/WS JSON-RPC gateway with fail-closed auth, bounded mutation admission, private action relay, durable FastPay certificate outbox).
- **Core research questions:**
  1. How do **W3C DIDs / Verifiable Credentials**, **ERC-3643 (T-REX)**, **XRPL Trust Lines + Credentials/Permissioned Domains (XLS-70/80/81)**, and **ZK-KYC / Polygon ID / Privado ID** solve institutional eligibility, revocation, and freeze/clawback without breaking composability?
  2. What are the browser/extension/WASM **wallet security threat models** — specifically key derivation (`Argon2id` / `BIP-39` adapted for PQ seeds), WASM memory-zeroization limitations in JavaScript/V8, extension supply-chain & blind-signing attacks, and **institutional custody / exchange integration** (HSM, MPC, cold-signing, hot/warm/cold tiering for ML-DSA/SLH-DSA)?
  3. What are the architecture patterns and DoS/privacy hardening requirements for **wallet-proxy / RPC gateways** (rate-limiting, auth isolation, durable outbox delivery guarantees, private-action relay metadata protection)?
  4. What are the canonical failure modes of **on-chain NFT escrow/offer engines** (front-running, royalty/fee bypass, metadata mutability/rug-pulls, cross-chain migration replay)?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Standards:* W3C DID Core 1.0 & VC Data Model 2.0, ERC-3643 (T-REX), XRPL XLS-20 / XLS-70 / XLS-80, NIST SP 800-63B / FIPS 140-3, OWASP Browser Extension Security, EIP-712 / clear-signing standards.
  - *Academic & Audits:* Chrome/browser-wallet security audits (MetaMask, Phantom, Rabby, Keplr — Trail of Bits / Cure53 / Zellic); WASM side-channel and memory-safety papers; institutional crypto custody & MPC/HSM reviews (Fireblocks, Anchorage, Coinbase Custody).
- **Adversarial counter-evidence to hunt for:** JavaScript/WASM inability to guarantee physical RAM zeroization after GC/heap copy, browser extension `postMessage` / content-script injection exploits, blind-signing phishing, and wallet-proxy outbox double-submission or eclipse attacks.

---

### Track T13 — AI-Assisted Governance, Deterministic LLM Indexing & Information Hive Mind

- **SuperStructure components:** `whitepaper` (`§1.11`), Priorities `#1` (Hive Governance), `#3` (Validator Program), `#10` (Information Hive Mind)
- **Whitepaper coverage:** `§1.11`, `§2.4`, `Part 3`
- **Target feature research doc:** `docs/research/literature/ai-governance-and-deterministic-indexing.md`
- **L1v2 current design:** AI-scored thematic/buy-side indexing with byte-exact deterministic GPU replay (demonstrated off-chain with Qwen 3.8 across top-1000 equities on H200), options TEE indices, Hive Chat governance sessions, and decentralized Task Node work evaluation / reward loops.
- **Core research questions:**
  1. What does systems/ML literature show about **bit-exact deterministic LLM inference on GPUs** — specifically floating-point non-associativity in cuBLAS/FlashAttention, batch-size variance, hardware/driver/CUDA-version sensitivity, and quantized/fixed-point vs FP16/BF16 reproducibility?
  2. How do **verifiable AI execution paradigms** compare for financial indexing and governance: **Deterministic replay** vs **TEE-ML (NVIDIA H100/H200 Confidential Computing)** vs **opML (optimistic fraud proofs)** vs **zkML (EZKL, Giza, Jolt/Lagrange)** on cost, latency, model-size ceiling, and security assumptions?
  3. What are the **adversarial security risks** of AI-scored indices and governance (indirect prompt injection via SEC filings/web data, data poisoning, model-weight backdoors, Goodhart's Law / gaming of public rubrics, sybil collusion in decentralized task marketplaces)?
  4. What is the financial/regulatory literature on **algorithmic / AI-constructed financial indices** (IOSCO Principles for Financial Benchmarks, EU Benchmarks Regulation, SEC fiduciary/adviser considerations for systematic vs discretionary index rules)?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Academic:* He & Lab (2025) *Defeating Nondeterminism in LLM Inference* (Thinking Machines / deterministic batch-invariant kernels); Conway et al. (2024) *opML: Optimistic Machine Learning on Blockchain*; Kang et al. / Chen et al. *zkML* benchmarks; NVIDIA H100/H200 Confidential Computing architecture & security analyses; Greshake et al. (2023) *Not What You've Signed Up For: Indirect Prompt Injection* (AISec); IOSCO *Principles for Financial Benchmarks* (2013).
  - *Comparables:* Bittensor, Ritual, Modulus/EZKL, Phala/dStack GPU TEEs, Numerai, index providers (MSCI, S&P DJI, Solactive systematic rulesets).
- **Adversarial counter-evidence to hunt for:** Cross-GPU-architecture nondeterminism (H200 vs B200 vs A100 failing bit-exact replay), indirect prompt injection embedded in corporate filings/earnings transcripts manipulating index weights, and sybil/collusion attacks on AI-judged reward networks.

---

### Track T14 — Institutional Buy-Side Business Case, Legal Perimeter & Competitive Landscape

- **SuperStructure components:** `whitepaper` (`Part 2`), `navcoin`, `orchard`, `consensus`
- **Whitepaper coverage:** `§2.1`–`§2.8`
- **Target feature research doc:** `docs/research/literature/institutional-business-case-and-competitors.md`
- **L1v2 current design:** Buy-side institutional entry via NAVCoins (targeting funds, credit/equity/ETF/options/ultrashort wrappers), issuer spread/fee economics (whitepaper models 55 bps round-trip / ~$18M principal break-even against $100k fixed cost), dedicated L1 thesis, and legal/eligibility wrapper boundaries.
- **Core research questions:**
  1. What are the **actual institutional cost structures** of traditional fund administration, transfer agency, custody, NAV audit, and secondary-market execution (basis points and fixed annual dollars by AUM tier: $10M, $50M, $250M, $1B+) — and where does Post Fiat's break-even arithmetic sit relative to industry benchmarks?
  2. How does Post Fiat L1v2 compare head-to-head across **technical architecture, privacy model, validator governance, post-quantum posture, and real institutional traction** against:
     - **Canton Network** (Daml, Global Synchronizer, sub-transaction privacy, Goldman/Broadridge/DTCC adoption),
     - **Ethereum / L2s + ERC-3643 / Securitize / BlackRock BUIDL / Ondo**,
     - **XRPL** (authority UNL, DEX, MPTs, Credentials/Permissioned Domains, zero PQ privacy),
     - **Stellar** (SCP, Franklin Templeton BENJI),
     - **Kinexys (JPMorgan Onyx)**, **Provenance (Figure)**, **Avalanche Evergreen**, and **Hedera**?
  3. What are the **concrete legal and regulatory constraints** on issuing and privately transferring tokenized fund/NAV claims under:
     - **US securities law** (Securities Act Reg D / Reg S / Rule 144A, Investment Company Act of 1940 §3(c)(1)/§3(c)(7), Exchange Act Transfer Agent Rule 17Ad, Broker-Dealer ATS rules),
     - **EU frameworks** (MiCA exclusions for financial instruments, EU DLT Pilot Regime, MiFID II / CSDR),
     - **Global AML/CFT** (FATF Travel Rule & VASP guidance applied to shielded pools with selective disclosure)?
  4. What is the **token-economics literature** on **fixed-supply, fee-burn, zero-subsidy L1 native assets** (PFT value accrual, fee-burn velocity, validator security budget without inflation)?
- **Seed literature, standards & comparables to retrieve and expand:**
  - *Industry & Regulatory:* BIS / Project Guardian (MAS) tokenization reports (2023–2026); BCG / McKinsey / Citi GPS / Oliver Wyman institutional tokenization cost studies; SEC statements/no-action letters on blockchain transfer agents & tokenized funds; ESMA DLT Pilot Regime reports; FATF Virtual Assets guidance; ICI / EY / PwC hedge-fund & ETF operating-expense surveys.
  - *Academic:* Cong, Li & Wang (2021) *Tokenomics*; Prat et al. / Chiu & Koeppl (2019) *Blockchain-Based Settlement for Asset Trading* (RFS); Budish (2018) & Auer (2019) on fee-only security budgets without block subsidies.
- **Adversarial counter-evidence to hunt for:** Why previous institutional L1s struggled to win liquidity away from Ethereum/Canton, regulatory blocks on shielded transfers of §3(c)(7) / Reg D securities without protocol-enforced allowlists, and fee-burn-only native tokens failing to capture value when fee volume is low.

---

## 4. Execution Plan & Per-Feature Research Dossier Backlog

### 4.1 Recommended Execution Waves

To maximize immediate impact on both the **Whitepaper** and **mainnet architecture hardening**, run the deep research agents in three waves:

| Wave | Priority | Tracks | Target Dossier Paths (`docs/research/literature/`) | Primary Payoff |
|---|---|---|---|---|
| **Wave 1 (Whitepaper Core & P0 Gaps)** | **P0** | `T01`, `T02`, `T04`, `T05`, `T06`, `T07`, `T14` | `navcoin-and-reserve-proofs.md`, `asset-orchard-and-confidential-exchange.md`, `private-exchange-market-microstructure.md`, `consensus-cobalt-and-formal-verification.md`, `fastpay-and-fastswap-lanes.md`, `pq-cryptography-and-transport.md`, `institutional-business-case-and-competitors.md` | Directly resolves every major external-evidence, competitor, regulatory, and theoretical calibration gap flagged in Whitepaper TIH reviews. |
| **Wave 2 (Performance, Bridges, PQ Privacy & AI)** | **P1** | `T03`, `T08`, `T09`, `T13` | `pq-private-payments-binius.md`, `storage-execution-and-global-latency.md`, `cross-chain-trustless-bridges.md`, `ai-governance-and-deterministic-indexing.md` | Grounds the 1.5s global finality roadmap, SP1 bridge security assumptions, Binius PQ pool audit prep, and deterministic GPU indexing claims. |
| **Wave 3 (Ecosystem, Custody & Overlay)** | **P2** | `T10`, `T11`, `T12` | `shielded-perp-venue-funding.md`, `pq-messaging-and-pfnet-overlay.md`, `identity-nfts-and-pq-wallet-custody.md` | Hardens Task Node Devnet cutover, WASM wallet / `wallet-proxy` custody boundaries, `pf.msg.v1` / `PFNET/1`, and Hyperliquid/Lighter shielded funding. |

### 4.2 Standardized Template for Each Feature Research Dossier

Every downstream dossier created under `docs/research/literature/<track-slug>.md` should follow this uniform schema so SuperStructure, reviewers, and whitepaper authors can consume it directly:

```markdown
# Literature & External Research Dossier: <Feature / Track Name>

- **Track ID:** Txx
- **SuperStructure components:** `<component-1>`, `<component-2>`
- **Whitepaper sections covered:** `§x.y`, `Part 3`
- **Research date:** YYYY-MM-DD
- **Scope:** Academic papers, normative standards, external security audits, postmortems, and live comparables.

## 1. Executive Synthesis (5–10 bullets)
- What external research strongly validates in Post Fiat L1v2
- Where external research sets hard bounds or warns of failure modes
- Highest-leverage engineering or whitepaper updates

## 2. Annotated Bibliography (Grouped by Sub-Question)
| # | Citation (Authors, Title, Venue, Year, ID/URL) | Tier | Relation (`SUPPORTS` / `BOUNDS` / `CHALLENGES` / `COMPARABLE`) | Key Result | Post Fiat L1v2 Delta |

## 3. Comparative Architecture Matrix
- Side-by-side table comparing Post Fiat L1v2 vs 3–6 leading external protocols/systems on concrete metrics.

## 4. Known Failure Modes, Attacks & Impossibility Results
- Explicit checklist of external bugs, exploits, and theoretical limits that Post Fiat tests, audits, or Lean proofs must rule out.

## 5. Direct Whitepaper & Spec Patch Recommendations
- Concrete citations, numerical calibrations, and claim-boundary clarifications ready to fold into `docs/whitepaper.md` and `docs/specs/`.
```

### 4.3 SuperStructure Integration Checklist

When each feature dossier lands:

1. Commit the dossier under `docs/research/literature/<track-slug>.md` on `superstructure/manifests` (or sync from `main`).
2. Add a `[[docs]]` entry pointing to it in each matching `superstructure/<component>/component.toml`.
3. Add a row in `docs/research/README.md`.
4. Run `scripts/check-superstructure` to confirm zero broken paths or manifest errors.
5. Refresh SuperStructure so the research dossier is browsable directly inside each feature box on the map.
