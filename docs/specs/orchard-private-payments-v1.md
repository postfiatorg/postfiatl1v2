# Orchard Private Payments Specification

> **Document structure and implementation status.**
> - **Part I — Normative `asset-orchard-v2` Specification (not yet built on `public/main`):** [Part I](#part-i-normative-asset-orchard-v2-specification) specifies Post Fiat's target mainnet shielded payment protocol (`V2-1` through `V2-6`). It defines the pinned crate baseline, fixed Halo2 circuit domains (`k = 12` Action and `k = 11` `PricingCheck`), PLONKish gate constraints, binary wire schemas, `BLAKE2b-256` transaction digests, Bech32m key formats, and pre-mainnet assurance gates. Exact synthesized row counts, canonical proof byte lengths, golden test vectors, and hardware latency benchmarks are locked during implementation under [V2-6.4](#v2-6-mainnet-launch-gates-formal-proofs-audits-and-tests).
> - **Part II — Appendix A: Legacy `asset-orchard-v1` (`v1.1`) Devnet-2 Baseline (deprecated for mainnet):** [Part II](#part-ii-appendix-a-legacy-asset-orchard-v1-devnet-2-baseline) documents the currently deployed devnet-2 protocol (`R1`–`R41`), pinned to commit `cd480946c5ea48a96d1ca20aafbcfe77341dc210` (verified unchanged in `crates/privacy_orchard` through `42cdd44e0`). On devnet-2, deposit binding (`H`) activated at block 2263 and sound circuits (`S`) at block 2264, with **0 of 3 required external security reviews passed** and no recorded live deposit, swap, or private withdrawal under `H` and `S`. **`asset-orchard-v1` is prohibited from holding mainnet capital** and is retained solely for devnet-2 archive replay and withdrawal-only sunset.

## Glossary

- **Anchor.** A saved Merkle-tree root of the pool's note commitment tree from an earlier finalized block. Spenders prove membership under an anchor without revealing which leaf they spend.
- **Batch verification.** Verifying multiple Halo2 proofs together in one randomized validator multi-scalar multiplication rather than one by one.
- **B23 facility.** A governed NAVCoin issuance and redemption facility with a named spread recipient. Private redemption is blocked so the public path books the spread credit.
- **Clean-slate pool isolation.** Deploying a repaired shielded protocol in a new pool starting from zero notes while locking the older pool to withdrawals only across a public balance counter (turnstile). Historical flaws in an older pool cannot drain funds deposited into the new pool.
- **DAP.** Decentralized Anonymous Payment, the Zerocash academic security model for private payments that hide sender, recipient, and value while preventing inflation.
- **Diversifier (`d`).** An 11-byte tag allowing one wallet to derive many unlinkable receiving addresses (`g_d`, `pk_d`) from a single spending key.
- **Faerie Gold attack.** A spend-blocking attack in which a sender tricks two distinct output notes into sharing the same uniqueness input (`rho`), causing their future nullifiers to collide.
- **H and S.** Devnet-2 upgrade heights on `asset-orchard-v1`. Height `H` binds new deposits to their public burn amount and adds policy checks to disclosed withdrawals. Height `S` activates the repaired `v1` circuits.
- **Halo2 circuit soundness audit.** An independent cryptographic review of every polynomial gate, lookup table, and wiring constraint in a zero-knowledge circuit to verify that no prover can forge valid proofs for false statements.
- **Homomorphic value commitment and binding signature.** A Pedersen curve commitment (`cv^net`) to one Action's hidden net value in one asset. Validators sum these commitments across Actions and verify one joint RedPallas signature to confirm zero inflation per asset without observing individual amounts.
- **NAVCoin, reserve packet, band, and FX fix.** A NAVCoin tracks governed net asset value against a settlement asset. A reserve packet supplies the epoch price, a band bounds allowed drift in basis points, and an FX fix binds a negotiated quote and fill limit.
- **Non-custodial swap construction (PCZT).** A Partially Constructed Shielded Transaction workflow in which each counterparty retains its spending keys and note openings locally, proves its own side of the swap, verifies the counterparty's proofs, and joins a binding signature without a trusted builder.
- **Note.** A private coin record holding one asset type, an integer value, an owner address, and blinding randomness. Only its commitment and encrypted ciphertexts appear on-chain.
- **Nullifier.** A one-use serial number published when a note is spent. Spending the same note twice reproduces the same nullifier, which consensus rejects.
- **PQ pool.** A separate post-quantum shielded ledger with isolated keys, commitments, and balances.
- **Quantum-recoverable note plaintext.** A structured note encoding (ZIP 2005) storing a recovery seed inside the encrypted note so holders can prove ownership with hash-based proofs and migrate funds to a post-quantum pool if elliptic-curve assumptions weaken.
- **Split-note action.** A uniform shielded slot pairing one input and one output of the same asset. A split input references an existing pool note to prove an asset is valid without spending it, enabling private change outputs, merges, and post-bootstrap deposits.
- **Viewing keys (`ivk`, `fvk`, `ovk`).** Read-only keys derived from a spending key. An incoming viewing key (`ivk`) decrypts received notes; a full viewing key (`fvk`) and outgoing viewing key (`ovk`) allow read-only auditing of both incoming and outgoing transfers without spend authority.

---

## Part I: Normative `asset-orchard-v2` specification

Every rule in `V2-1` through `V2-6` specifies Post Fiat's target mainnet protocol. None of `V2-1` through `V2-6` is implemented on `public/main` today. RFC 2119 keywords (`MUST`, `MUST NOT`, `SHOULD`, `MAY`) apply strictly to protocol rules, consensus validators, full nodes, and wallet software.

**Field notation (Zcash Protocol Specification §5.4.9.6 and ZIP 226):**
- `q_P` denotes the Pallas base field modulus (`0x40000000000000000000000000000000224698fc094cf91b992d30ed00000001 > 2^254`), equal to the Vesta scalar field modulus and the native Halo2 circuit field `F_{q_P}`.
- `r_P` denotes the Pallas scalar field modulus (`0x40000000000000000000000000000000224698fc0994a8dd8c46eb2100000001`), used for Pallas scalar multiplications, value-commitment blinding scalars `rcv`, and RedPallas signatures.

### Rationale and `v1.1` gap remediation

Rather than patching `asset-orchard-v1` in place, `asset-orchard-v2` starts from a clean-slate pool and replaces `v1.1`'s bespoke circuits, shared swap builder, JSON-in-JSON batch hashing, and vendored Halo2 fork. An internal engineering gap review of `v1.1` against ZIP 224, ZIP 226, Halo (IACR 2019/1021), and Zerocash (IACR 2014/349) cataloged 7 root defects spanning 5 critical (P0) and 10 high (P1) divergences. This internal review is separate from the 3 required external human security reviews (specification fact-check, Rust code review, and Halo2 soundness audit), of which `0 of 3` have passed on `v1.1`.

| Root defect in `v1.1` | Benchmark gaps (5 P0 + 10 P1) | `asset-orchard-v2` architectural decision and status |
| --- | --- | --- |
| 1. In-place soundness upgrades without pool isolation | 1 P0 (ZIP 224) | Rejects in-place upgrades; starts `v2` from zero notes with zero legacy verifying keys ([V2-1](#v2-1-pool-isolation-turnstile-bounds-and-pause-controls), unbuilt; verified under [V2-6](#v2-6-mainnet-launch-gates-formal-proofs-audits-and-tests)) |
| 2. Whole-note swaps without Split Notes or homomorphic `cv^net` | 1 P0 (ZIP 226) · 2 P1 (ZIP 224, Zerocash) | Rejects separate swap/egress/split circuits; adopts one uniform `k = 12` Action circuit plus `k = 11` `PricingCheck` ([V2-2](#v2-2-circuit-statements-and-gate-constraints), unbuilt; gated on formal proof and audit) |
| 3. Custodial shared swap builder and spent-commitment leaks ([R18](#rule-r18)) | 1 P0 (Zerocash) · 2 P1 (ZIP 224, ZIP 226) | Rejects shared builders and enclave provers; mandates local proving, 3-message Binding Signature, and R18/R23 removal ([V2-3](#v2-3-non-custodial-swaps-and-leak-removal), unbuilt; gated on formal signing reduction) |
| 4. Primary-action future-nullifier disclosure ([R24](#rule-r24)) | 3 P1 (ZIP 224, ZIP 226, Zerocash) | Executes private-primary actions in one `V2Bundle` using `split_flag = 1`, removing the singleton tree and second proof ([V2-2](#v2-2-circuit-statements-and-gate-constraints), [V2-3](#v2-3-non-custodial-swaps-and-leak-removal), unbuilt; gated on `L-IND` reduction) |
| 5. Un-audited custom circuits, Halo2 fork, and legacy verifying keys | 1 P0 (Halo) · 1 P1 (Halo) | Drops the 361-line Halo2 fork and `v1` keys in favor of unmodified upstream IPA `halo2_proofs 0.3.2` ([V2-2](#v2-2-circuit-statements-and-gate-constraints), [V2-4](#v2-4-canonical-binary-wire-format-digests-and-dos-budgets)); external audit enforced as hard gate ([V2-6](#v2-6-mainnet-launch-gates-formal-proofs-audits-and-tests)) |
| 6. No formal DAP security proof | 1 P0 (Zerocash) | Enforces formal `L-IND`, `TR-NM`, and `BAL` reductions as a hard pre-mainnet gate ([V2-6](#v2-6-mainnet-launch-gates-formal-proofs-audits-and-tests)); rejects capped-TVL launch before proofs pass |
| 7. Malleable JSON batch IDs and unamortized `SingleVerifier` | 2 P1 (ZIP 226, Halo) | Mandates canonical binary structs, `BLAKE2b-256` tree digests, and per-`k` CSPRNG `BatchVerifier` ([V2-4](#v2-4-canonical-binary-wire-format-digests-and-dos-budgets), unbuilt; verified by code review and benchmarks) |

### Delta from upstream Orchard and ZIP 226

`asset-orchard-v2` reuses base Orchard gadgets from `orchard 0.14.0` and unmodified `halo2_proofs 0.3.2`, implements ZIP 226 multi-asset extensions in Post Fiat's own circuit crate, and introduces six explicit deviations. External audits under [V2-6](#v2-6-mainnet-launch-gates-formal-proofs-audits-and-tests) MUST audit the full Action circuit, `PricingCheck`, and every deviation below rather than inheriting upstream Zcash audit coverage.

| Deviation | Exact change | New public leakage | Required proof / audit gate | Operational consequence |
| --- | --- | --- | --- | --- |
| 1. 1-atom Bootstrap Issuance Output | Zero-proof public note (`tx_kind = 0x02`, `amount == 1`, `rcm != 0`, consensus `rho_issuance`, bound by `deposit_auth_sig`) when `note_count(asset) == 0` | Public 1-atom genesis note's `(g_d, pk_d)`, `psi`, and `rcm` | Formal `BAL` / `TR-NM` proof of `rho_issuance` uniqueness and deposit binding; code review | Each newly registered custom asset requires one 1-atom bootstrap deposit before private deposits, primary actions, or swaps |
| 2. Split-input deposits and R24 mints | `split_flag = 1` referencing a committed note of `AssetBase` paired with `value_balance_a < 0` matched to `V2DepositBurnSection` or `V2PrimaryActionSection` | Public deposit/mint amount and burn/route fields; recipient stays private | Formal `L-IND` (`psi^nf`, `L^Orchard`) and `BAL` (mandatory Merkle path on custom assets) reductions | Light wallets fetch bootstrap openings and Merkle frontiers via a paginated batch RPC and verify them against finalized state |
| 3. In-circuit `enable_flags` pause bits | Adds 1 instance element `enable_flags = b_0 + 2*b_1 + 4*b_2` and 3 quadratic pause gates in Action (`k = 12`) | None beyond public governance state | Halo2 constraint audit of booleanity, `v'` gating, and split/dummy non-interference | Exit-only mode (`b_1 = 0`) forbids positive-value shielded change outputs, forcing whole-note exits funded via `fee_mode = 0x01` |
| 4. Post Fiat personalization and governance `AssetBase` | Unconditional 6-field `NoteCommit^{OrchardZSA}` for native `PFT` and custom assets; off-circuit registry `AssetBase`; in-circuit `AssetBase.x != V^Orchard.x` | None beyond public asset registry | DL-independence check on generator set; constraint audit of `1,342 + 8` bit padding | Native `PFT` adds 26 Sinsemilla words vs. upstream Orchard (`135` vs. `109`), fitting in `k = 12` |
| 5. Tier-2 `PricingCheck` (`k = 11`) and leg equality | Companion `k = 11` proof bound to `Bundle_A` via `cv_A_base + cv_A_quote == sum(cv^net_i)` enforcing R8/R14 on `tx_kind = 0x03` | Public R14 claim, leg direction, and standardized arities `{2, 4, 8, 12}`; amounts `(b, q)` hidden | Formal `BAL` leg-binding reduction under Pallas DL; Halo2 audit of `PricingCheck` | 3 proofs per swap bounds throughput under block proof and Action caps ([V2-4.4](#v2-4-canonical-binary-wire-format-digests-and-dos-budgets)); `tx_kind = 0x01` retains unrestricted ZIP 226 semantics |
| 6. 3-message RedPallas Binding Signature | 3-message commit-reveal protocol over `bvk` without publishing `B_A = [bsk_A]R^Orchard` | None on-chain (identical 64-byte `(R, s)`) | Formal unforgeability reduction (adaptive corruption, rogue nonces, concurrent Wagner); Rust state-machine audit | Party B holds a `4–6` s last-mover abort option after Message 3 ([V2-3.1](#v2-3-non-custodial-swaps-and-leak-removal)) |

### Carried-over rules from `v1.1`

`asset-orchard-v2` removes `pool_domain` from note commitments and binds `(chain_id, genesis_hash, tx_version, pool_id = "asset-orchard-v2", expires_at_height)` through `header_digest` ([V2-4.2](#v2-4-canonical-binary-wire-format-digests-and-dos-budgets)). Thirteen rules from [Part II](#part-ii-appendix-a-legacy-asset-orchard-v1-devnet-2-baseline) carry forward and rebind onto `V2Transaction` binary structures as follows:

| `v1.1` rule | Semantics carried into `asset-orchard-v2` | `v2` binary binding and changes |
| --- | --- | --- |
| [R1](#rule-r1) | Canonical `asset_id` validation and SHA3-384 asset-tag limbs `(tag.lo, tag.hi)` | Applied on all sections carrying `asset_id`; supplies `u128_le(tag.lo) \|\| u128_le(tag.hi)` to `AssetBase` derivation |
| [R8](#rule-r8) | Deterministic floor rounding `q = floor(b * n / d)` with `d in [1, 2^32]` | Enforced in-circuit by `PricingCheck` `(P1)`–`(P2)` on `tx_kind = 0x03` |
| [R14](#rule-r14) | Governed NAV/FX band (`abs(n*D - N*d) * 10,000 <= N*d * band_bps`) and active FX reservation | Reads `V2SwapPricingSection`; `v1.1` legacy height-608 divisor branch removed |
| [R16](#rule-r16) | Output commitment uniqueness across the pool | Checked on every `V2Action.cmx_new` and `V2BootstrapIssuanceOutput` `cmx` |
| [R19](#rule-r19) | Signed public-burn validation and replay prevention on deposits | Reads `V2DepositBurnSection`; replaces `v1.1`'s public note opening with `deposit_auth_sig` over `sighash` |
| [R20](#rule-r20) | Per-asset turnstile accounting (`live_total = ingress_total - egress_total >= 0`) | `ingress_total` adds `-value_balance` (`< 0`) and bootstrap `amount`; `egress_total` adds `+value_balance` (`> 0`) and shielded `fee_pft` |
| [R22](#rule-r22) | Withdrawal policy lookup and compliance predicate check | Reads `V2WithdrawalPolicySection` bound into `policy_digest` |
| [R24](#rule-r24) | Governed private-primary NAVCoin issue and redemption route validation | Reads `V2PrimaryActionSection`; executes in one `V2Bundle` with no second proof or future-nullifier leak |
| [R36](#rule-r36) | Startup verifying-key synthesis prewarming and pinned fingerprint assertion | Synthesizes `k = 12` Action and `k = 11` `PricingCheck` VKs from unmodified `halo2_proofs 0.3.2` |
| [R38](#rule-r38) | Bridge-supply and Solana exit-backing reconciliation | Reads `v2` per-asset `live_total` from R20 across deposits, withdrawals, and primary actions |
| [R39](#rule-r39) | Issued-asset eligibility gating and NAVCoin vault floor rounding | Applied via `V2TransparentFlowEntry`, `V2DepositBurnSection`, `V2BootstrapIssuanceOutput`, and `V2PrimaryActionSection` |
| [R40](#rule-r40) | Strict pool isolation between Orchard and PQ pools | `asset-orchard-v2` stays isolated from `asset-orchard-v1` and PQ pools; quantum recovery migrates via [V2-5](#v2-5-quantum-recoverability-institutional-keys-and-recipient-checks) |
| [R41](#rule-r41) | B23 facility spread-recipient protection blocking private redemption | Reads `V2PrimaryActionSection.route_id` and rejects `tx_kind = 0x05` redemption on B23 routes with a named spread recipient |

### V2-1. Pool isolation, turnstile bounds, and pause controls

1. **Pool identity, native asset, and empty genesis.** `asset-orchard-v2` MUST use `pool_id = "asset-orchard-v2"` and `tx_version = 2` inside `header_digest`. Native `PFT` is the native shielded asset (`is_native_asset = 1`, `AssetBase = V^Orchard`). Every other governance-registered issued asset is a custom asset (`is_native_asset = 0`, `AssetBase != V^Orchard`). Mainnet genesis MUST initialize `asset-orchard-v2` with zero notes, zero nullifiers, and an empty depth-32 commitment tree.
2. **Withdrawal-only sunset of `asset-orchard-v1`.** On chains with prior `v1` history, governance disables new `v1` deposits and swaps upon `v2` activation, leaving `asset-orchard-v1` withdrawal-only across its transparent turnstile. Mainnet `v2` binaries MUST strip all `v1` pre-S verifying keys (Swap v3/v4, One-note v1/v2), strip R26 devnet-2 allowlists, and remove R14's legacy height-608 divisor branch.
3. **Signed 64-bit value cap and registry-derived transparent flows.** Following ZIP 209 and ZIP 226, every note value, deposit, withdrawal, and transparent flow magnitude MUST satisfy `0 <= value <= MAX_VALUE = 2^63 - 1` (`9,223,372,036,854,775,807`). Per-asset turnstile state MUST enforce `live_total = ingress_total - egress_total >= 0` in checked 128-bit arithmetic, plus an optional governance-configured `live_total <= max_live_total` ceiling for post-audit ramp-up.
   - **Registry derivation:** Transparent flows MUST carry canonical governance-registered `asset_id` strings, never raw prover-supplied `AssetBase` points. Consensus MUST reject unknown, zero (`value_balance == 0`), out-of-range (`|value_balance| > 2^63 - 1`), unsorted, or duplicate `asset_id` entries. Using the two 128-bit limbs `(tag.lo, tag.hi)` computed by [R1](#rule-r1)'s SHA3-384 asset-tag construction, consensus derives `AssetBase_a = V^Orchard` for native `PFT` and `AssetBase_a = PallasHashToCurve("postfiat.asset_orchard.v2.asset_base", u128_le(tag.lo) || u128_le(tag.hi))` for custom assets. Consensus MUST reject any custom-asset point in `{O_P, V^Orchard, -V^Orchard, R^Orchard, K^Orchard, L^Orchard, SpendAuthG}`.
   - **Decoupled fee and flow direction matrix:** Transaction fees (`fee_pft` and `fee_mode` in `V2Transaction`) are accounted separately from `V2TransparentFlowEntry` so native `PFT` deposits and withdrawals never collide with shielded fee deductions:
     - `value_balance_a < 0` (shielding value into the pool) MUST be rejected on `tx_kind = 0x01`, `0x03`, and `0x04`. It MUST be permitted only on `tx_kind = 0x02` (`bundle_count == 1`, matched to `V2DepositBurnSection`) or `tx_kind = 0x05` (matched to `V2PrimaryActionSection`), and for custom assets requires `note_count(a) >= 1`.
     - `value_balance_a > 0` (unshielding value out of the pool) MUST be permitted only on `tx_kind = 0x04` (matched to `V2WithdrawalPolicySection`, where `value_balance_a == V2WithdrawalPolicySection.amount`) or `tx_kind = 0x05` (matched to `V2PrimaryActionSection`).
     - Shielded fees (`fee_mode == 0x00`) add `[fee_pft]V^Orchard` to the `bvk` balance equation and increment `egress_total_PFT += fee_pft` under R20. Transparent fees (`fee_mode == 0x01`) debit `fee_pft` from the signed `V2TransparentFeeSection` public account (or `burn_source` on `tx_kind = 0x02`) with zero impact on `bvk` or turnstile totals.
   - **Cross-language integer transport:** JavaScript gateways MUST encode integers exceeding `Number.MAX_SAFE_INTEGER` (`2^53 - 1`) as canonical decimal strings or `BigInt` values mapped to little-endian binary `u64` / `i64`.
4. **Bounded rolling anchor window (`N = 512` finalized blocks).** Active consensus state MUST retain a ring buffer of post-block commitment-tree roots from the latest `N = 512` distinct finalized blocks (~16 KiB active state); archive nodes retain full checkpoints independently. At 2-second finality, `N = 512` blocks yields ~17 minutes of anchor validity. Operational note: interactive trading desks complete compliance pre-clearance before locking the PCZT anchor, and air-gapped cold-storage custodians whose HSM quorum ceremonies exceed 17 minutes either pre-authorize an execution delegate or run final proving and signing after quorum approval inside a fresh anchor window.
5. **Granular pause controls and exit-only operational rule.** Governance exposes four orthogonal switches aligned with ZIP 226 `enableZSA`: `orchard_pool_paused`, `enable_orchard_spends` (`b_0`), `enable_orchard_outputs` (`b_1`), and `enable_custom_assets` (`b_2`). Every Action proof binds `enable_flags = b_0 + 2*b_1 + 4*b_2` as a public instance element, and consensus MUST reject any bundle whose `enable_flags` does not equal the including block's active flags.
   - **Exit-only mode (`b_0 = 1`, `b_1 = 0`):** Setting `b_1 = 0` enforces `v^new = 0` in-circuit on every Action. Each Action still appends a zero-value dummy output `cmx^new` to preserve uniform Action shape, so exit-only mode forbids positive-value shielded outputs (including shielded change) and forces whole-note transparent redemption across the turnstile. Because `fee_mode = 0x01` is permitted on `tx_kind = 0x04`, custom-asset holders without shielded `PFT`—and holders of large shielded `PFT` notes—exit cleanly by paying `fee_pft` transparently without deadlocking or forfeiting a note. Wallets MUST display this constraint during an emergency pause.
6. **Multi-pool wallet migration policy.** Following ZIP 315 guidance, once `asset-orchard-v2` activates, reference wallets MUST block new `v1` deposits and display turnstile privacy warnings on every transparent crossing. Because `v1` forbids splitting or merging notes, wallets SHOULD guide holders through staggered whole-note withdrawals from `v1` across distinct blocks before re-depositing into `v2`.

### V2-2. Circuit statements and gate constraints

#### Pinned upstream cryptographic baseline and generators

`asset-orchard-v2` drops the 361-line vendored `third_party/halo2_proofs` patch and pins unmodified upstream Rust crates matching the verified workspace lockfile. Base Orchard gadgets come from `orchard 0.14.0`, while ZIP 226 multi-asset extensions (`NoteCommit^{OrchardZSA}`, `split_flag` gating, `L^Orchard` nullifier term, variable-base `ValueCommit`) are implemented in Post Fiat's `asset_orchard_v2` circuit crate and audited in full under [V2-6.3](#v2-6-mainnet-launch-gates-formal-proofs-audits-and-tests):

| Crate | Pinned version / commit | Role in `asset-orchard-v2` |
| --- | --- | --- |
| `halo2_proofs` | `0.3.2` — unmodified upstream `zcash/halo2` commit `f6200adaa6ca064d8d2eaa6fcc5e2671232d7249` | IPA PLONK prover and `plonk::BatchVerifier` over Pasta curves (`vesta::Affine` commitments, `Blake2bRead`/`Blake2bWrite` `Challenge255` transcripts); KZG and trusted-setup backends are forbidden |
| `orchard` | `0.14.0` | Base Orchard Sinsemilla, MerkleCRH, CommitIvk, DeriveNullifier, and RedPallas gadget baseline (does not include ZIP 226 ZSA extensions) |
| `halo2_gadgets` | `0.5.0` | Fixed-base and variable-base ECC, Sinsemilla, and `P128Pow5T3` Poseidon chips |
| `pasta_curves` | `0.5.1` | Pallas and Vesta curve arithmetic (`F_{q_P}`, `F_{r_P}`) |
| `sinsemilla` | `0.1.0` | 10-bit Sinsemilla hash and commitment domain parameters |
| `reddsa` | `0.5.1` | Canonical RedPallas `SpendAuth` and `Binding` signatures (`RedPallasChallenge(R, vk, msg) = ToScalar(BLAKE2b-512("Zcash_RedPallasH", repr_P(R) \|\| repr_P(vk) \|\| msg))` per Zcash Protocol Specification §5.4.7) |
| `blake2b_simd` | `1.0.4` | 16-byte personalized `BLAKE2b-256` and `BLAKE2b-512` |
| `chacha20poly1305` | `0.10.1` | Fixed-width `612`-byte `enc_ciphertext` and `80`-byte `out_ciphertext` AEAD |

Curve generators `V^Orchard`, `R^Orchard`, `K^Orchard`, `L^Orchard`, `SpendAuthG`, the `PRF^{nfOrchard}` Poseidon constants, and the `MerkleCRH_32` domain `"z.cash:Orchard-MerkleCRH"` with empty-leaf constant `2` retain upstream `orchard 0.14.0` definitions (Zcash Protocol Specification §5.4.1.10 and §5.4.9.8). Post Fiat domain strings are used for `NoteCommit^{OrchardZSA}`, `AssetBase`, `issuance_rho`, `DiversifyHash`, and `enc_ciphertext` KDF. Upgrading `halo2_proofs` or any curve/gadget crate after audit requires incrementing the circuit generation ID and passing a new soundness review under [V2-6](#v2-6-mainnet-launch-gates-formal-proofs-audits-and-tests).

#### Tier 1: Uniform Action circuit (`asset_orchard.action.v2.0`, fixed `k = 12`)

- **Fixed circuit geometry:** Domain size `k = 12` (`4,096` rows), 10 advice columns, 1 instance column, 10-bit Sinsemilla fixed lookup table (`1,024` rows in dedicated fixed columns), maximum polynomial gate degree 5, and blinding row count derived parametrically from `ConstraintSystem::blinding_factors()`.
- **Estimated active row allocation (locked against `Circuit::synthesize` in CI under V2-6.4):** ~600 rows for two 135-word `NoteCommit^{OrchardZSA}` calls, ~1,050 rows for depth-32 `MerkleCRH` across two parallel Sinsemilla chips, ~380 rows for `CommitIvk` and `DeriveNullifier`, ~310 rows for `SpendAuth` and conditional `pk_d` scalar multiplication, ~260 rows for sign-magnitude variable-base `ValueCommit`, and ~26 rows for boolean, pause, range, `AssetBase`, and generation-ID gates (~2,626 active advice rows total, leaving ~1,470 rows of headroom).
- **Public instance vector (8 `F_{q_P}` elements per Action, chain-agnostic):** `[anchor, cv^net.x, cv^net.y, nf^old, rk.x, rk.y, cmx^new, enable_flags]`. For a `V2Bundle` with `m` Actions, the multi-instance Halo2 proof receives `m` ordered 8-element instance slices in `actions[0..m]` order, repeating `anchor` and `enable_flags` in every slice. Generation ID `const_field("asset_orchard.action.v2.0")` is pinned in a circuit-internal fixed column cell so it enters the `VerifyingKey` commitment under unmodified upstream `halo2_proofs`.

Every Action proof MUST enforce constraints `(A1)`–`(A10)` over `F_{q_P}`:

```text
(A1) Booleanity, mutual exclusion, and packed enable_flags:
     split_flag * (1 - split_flag)           = 0
     is_native_asset * (1 - is_native_asset) = 0
     split_flag * is_native_asset            = 0
     b_i * (1 - b_i)                         = 0    for i in {0, 1, 2}
     enable_flags - (b_0 + 2*b_1 + 4*b_2)    = 0

(A2) Effective input value and pause gates:
     v' - (1 - split_flag) * v^old           = 0
     (1 - b_0) * v'                          = 0    // spends paused => v' = 0
     (1 - b_1) * v^new                       = 0    // outputs paused => v^new = 0
     (1 - b_2) * (1 - is_native_asset)       = 0    // custom assets paused => native PFT only

(A3) Value range checks (6 ten-bit lookup limbs + 1 three-bit limb):
     v^old in [0, 2^63 - 1]
     v^new in [0, 2^63 - 1]

(A4) AssetBase validity and native/custom separation:
     AssetBase in P*  (y^2 = x^3 + 5 in F_{q_P}, AssetBase != O_P)
     is_native_asset * (AssetBase.x - V^Orchard.x) = 0
     is_native_asset * (AssetBase.y - V^Orchard.y) = 0
     (1 - is_native_asset) * ((AssetBase.x - V^Orchard.x) * inv_dx - 1) = 0
     // Constraining AssetBase.x != V^Orchard.x rejects both +V^Orchard and -V^Orchard.

(A5) Unconditional 6-field NoteCommit^{OrchardZSA} (1,342 bits + 0^8 = 135 ten-bit words):
     msg(note) = repr_P(g_d)[256] || repr_P(pk_d)[256] || I2LEBSP_64(v)[64]
                 || I2LEBSP_255(rho)[255] || I2LEBSP_255(psi)[255] || repr_P(AssetBase)[256] || 0^8
     cm^old = NoteCommit^{OrchardZSA}_{rcm^old}(msg(note^old))   // tag: "postfiat.orchard.v2.note_commit"
     cm^new = NoteCommit^{OrchardZSA}_{rcm^new}(msg(note^new))   // tag: "postfiat.orchard.v2.note_commit"
     Extract_P(cm^new) - cmx^new = 0
     // Both old and new notes share AssetBase; Sinsemilla bottom (⊥) is rejected.

(A6) Mandatory Merkle membership on all custom assets (including split_flag = 1):
     v^old * inv_v_old - (1 - is_zero_v_old) = 0
     v^old * is_zero_v_old                   = 0
     is_dummy - is_native_asset * is_zero_v_old = 0
     computed_root = MerkleCRH_32(Extract_P(cm^old), path, pos)  // Sinsemilla bottom (⊥) is rejected
     (1 - is_dummy) * (computed_root - anchor) = 0
     // Only native PFT dummy notes (v^old = 0, is_native_asset = 1, split_flag = 0) bypass Merkle checks.

(A7) Unconditional spend authority (Zcash Protocol Specification §4.17.4) and conditional ownership:
     ak in P*, sign(ak) = 0, g_d^old in P*
     rk = ak + [alpha]SpendAuthG                                 // verified against RedPallas SpendAuthSig
     en_owner = (1 - split_flag) * (1 - is_zero_v_old)
     ivk = CommitIvk(Extract_P(ak), nk, rivk)                    // Sinsemilla bottom (⊥) is rejected
     en_owner * (ivk * inv_ivk - 1)          = 0                 // ivk != 0 on real spends
     pk_d_calc = [ivk]g_d^old
     en_owner * (pk_d_calc.x - pk_d^old.x)   = 0
     en_owner * (pk_d_calc.y - pk_d^old.y)   = 0
     // For split_flag = 1 or native dummy inputs, wallets sample fresh ephemeral (ask, ak, nk).

(A8) Algebraic DeriveNullifier (mod q_P) and Faerie Gold uniqueness:
     psi_eff = (1 - split_flag) * psi^old + split_flag * psi^nf
     nf^old  = Extract_P([(PRF^{nfOrchard}_{nk}(rho^old) + psi_eff) mod q_P]K^Orchard
                         + cm^old + [split_flag]L^Orchard)
     rho^new - nf^old = 0
     // Off-circuit, split_flag = 1 derives psi^nf = ToBase^{Orchard}(PRF^{expand}_{split_nf_seed}([0x0A] || rho^old))
     // from 32 fresh CSPRNG bytes split_nf_seed. Consensus checks uniqueness of every Action's nf^old
     // (including dummy and split Actions) and inserts every nf^old into the global nullifier set.

(A9) Sign-magnitude variable-base ValueCommit:
     s_val * (1 - s_val)                     = 0
     mag in [0, 2^63 - 1]                                        // 63-bit lookup decomposition
     mag * inv_mag - (1 - is_zero_mag)       = 0
     mag * is_zero_mag                       = 0
     is_zero_mag * s_val                     = 0                 // canonical s_val = 0 when mag = 0
     (1 - 2*s_val) * mag - (v' - v^new)      = 0
     B_signed = (AssetBase.x, (1 - 2*s_val) * AssetBase.y)
     cv^net   = [mag]B_signed + [rcv]R^Orchard                   // wallets sample rcv in F_{r_P}^* (rcv != 0)
     // Uses complete Pallas addition and upstream halo2_gadgets zero-scalar handling when mag = 0.

(A10) Generation constant:
     fixed_gen_id = const_field("asset_orchard.action.v2.0")
```

**Homomorphic Binding Signature and single-party transaction types.** For any single-party `V2Bundle` of `m` Actions (`2 <= m <= 12`; wallets MUST pad 1-Action transactions to at least 2 Actions) with registry-verified transparent flows `[(asset_id_a, value_balance_a)]`, `fee_pft`, and `fee_mode in {0x00, 0x01}`, consensus computes:

```text
bvk = sum_{i=1..m}(cv^net_i) - sum_{a}([value_balance_a]AssetBase_a) - [(1 - fee_mode) * fee_pft]V^Orchard
```

Consensus MUST reject if `bvk == O_P`, and verifies a canonical RedPallas Binding Signature under `bvk` over `sighash` ([V2-4.2](#v2-4-canonical-binary-wire-format-digests-and-dos-budgets)):
- **Plain P2P shielded transfers (`tx_kind = 0x01`):** Single bundle (`m >= 2`), zero `flows`, paying `fee_pft` via `fee_mode = 0x00` or `0x01`. Matching ZIP 226 semantics, `tx_kind = 0x01` hides asset identities across Actions and permits arbitrary-ratio multi-asset transfers between cooperating counterparties without R14 checks. Consensus does not enforce secondary-market pricing bands on `tx_kind = 0x01`; `tx_kind = 0x03` exists specifically for institutional RFQ counterparties that require consensus-verified R14 FX reservations and NAVCoin pricing-band attestations.
- **Native `PFT` deposits (`tx_kind = 0x02`, `bundle_count = 1`):** Single bundle with a native dummy input (`v^old = 0`, `is_native_asset = 1`, `split_flag = 0`), `value_balance_PFT = -deposit_amount < 0`, `fee_mode = 0x01`, and `V2DepositBurnSection` with `deposit_auth_sig` over `sighash`. Recipient `(d, g_d, pk_d, rcm, psi)` remain private.
- **Post-bootstrap custom-asset deposits (`tx_kind = 0x02`, `bundle_count = 1`) and R24 primary mints (`tx_kind = 0x05`):** Once `note_count(a) >= 1`, subsequent deposits and primary mints execute inside a standard Action (`split_flag = 1` referencing a committed note of `AssetBase_a`, paired with `value_balance_a = -amount < 0` matched to `V2DepositBurnSection` or `V2PrimaryActionSection`). For transfers and swaps, wallets SHOULD prefer selecting a note already known to the wallet (spent in the same transaction, unspent, or previously spent, per ZIP 226) as the split input; for zero-balance receivers, full nodes MUST expose a paginated batch frontier RPC returning bootstrap openings and current Merkle paths for all governance-registered assets, which wallets MUST verify against finalized chain state.

#### Bootstrap Transparent Issuance Output (first 1-atom genesis deposit of a custom asset only)

When `note_count(a) == 0` for a newly registered custom asset `a`, no `split_flag = 1` Merkle witness exists. Every custom asset—including NAVCoins—MUST complete one 1-atom bootstrap deposit (`tx_kind = 0x02`, `bundle_count = 0`, `issuance_count = 1`, `fee_mode = 0x01`) before any private deposit, `tx_kind = 0x05` primary action, or `tx_kind = 0x03` swap is accepted. Consensus MUST reject a `V2BootstrapIssuanceOutput` whenever `tx_kind != 0x02`, `bundle_count != 0`, `note_count(a) > 0`, `amount != 1`, `orchard_pool_paused == true`, `enable_orchard_outputs == false`, or `enable_custom_assets == false`.

1. **Authenticated burn binding and consensus-derived `rho_issuance`.** Consensus validates `V2DepositBurnSection` (R19/R39) and verifies `deposit_auth_sig` under `burn_source`'s L1 public-ledger signing key over `sighash`, preventing mempool front-running or burn detachment. Consensus credits R20 `ingress_total` and `live_total` by `1` atom, charges `fee_pft` transparently to `burn_source`, derives `AssetBase` from `asset_id`, and computes:

```text
rho_issuance = HashToPallasBase("postfiat.asset_orchard.v2.issuance_rho", L(burn_source) || u64_le(burn_sequence) || u32_le(0))
```

Single-use `(burn_source, burn_sequence)` guarantees unique `rho_issuance`, preventing Faerie Gold collisions.
2. **Commitment recomputation and privacy boundary.** Consensus verifies `amount == 1`, `g_d in P*`, `pk_d in P*`, canonical `psi in F_{q_P}`, canonical non-zero `rcm in F_{r_P}^*`, exact `612`-byte `enc_ciphertext`, and exact `80`-byte `out_ciphertext` (encrypted using `cv^net = [1]AssetBase` for `PRF^{ock}`), recomputes `cm = NoteCommit^{OrchardZSA}_{rcm}(g_d, pk_d, 1, rho_issuance, psi, AssetBase)` (rejecting Sinsemilla bottom `⊥`), verifies `cmx` is absent from the pool (R16), and inserts `cmx`. `note_seed` MUST NOT appear in plaintext on-chain. Wallets MUST use a fresh single-use diversified address `(d, g_d, pk_d)`; spending keys, `nk`, `rivk`, and the note's future nullifier remain private.
3. **Canonical commitment-tree insertion order.** Within every transaction, consensus MUST append output commitments in exact order: (1) `Bundle_A` Action `cmx^new` in array order, (2) `Bundle_B` Action `cmx^new` in array order, and (3) `V2BootstrapIssuanceOutput` `cmx`.

#### Tier 2: Companion `PricingCheck` circuit (`asset_orchard.pricing_check.v2.0`, fixed `k = 11`)

To enforce governed R8/R14 NAV/FX floor pricing over unpartitioned odd-lot multi-action swaps (`tx_kind = 0x03`) without sharing note openings:

1. **Unpartitioned swap bundles, standardized arities, and fixed `fee_A = 0`.** Party A proves `Bundle_A` and Party B proves `Bundle_B`. Consensus MUST require `action_count in {2, 4, 8, 12}` on both bundles and `Bundle_A.anchor == Bundle_B.anchor`. Party A publishes `(cv_A_base, cv_A_quote)` committing to its net traded quantities `(+b, -q)` with blinding scalars satisfying `r_Ab + r_Aq = sum_{i in Bundle_A}(rcv_i) mod r_P`. Swaps fix `fee_A = 0`: shielded fees (`fee_mode = 0x00`) are funded by `Bundle_B`, or transparent fees (`fee_mode = 0x01`) are funded by `V2TransparentFeeSection`. No `cv_B_*` points are published.
2. **Consensus leg-commitment and balance equations.** Validators MUST verify both Pallas point equations and reject `bvk == O_P`:

```text
(1)  cv_A_base + cv_A_quote == sum_{i in Bundle_A}(cv^net_i)
(2)  bvk = sum_{i in Bundle_A}(cv^net_i) + sum_{j in Bundle_B}(cv^net_j) - [(1 - fee_mode) * fee_pft]V^Orchard
```

When native `PFT` is itself the base or quote asset, `cv_A_base` (or `cv_A_quote`) commits to `b` (or `-q`) over `V^Orchard`, while `Bundle_B` absorbs `fee_pft` separately when `fee_mode == 0x00` without altering `(b, q)`. Subject to the formal `BAL` reduction required under [V2-6.1](#v2-6-mainnet-launch-gates-formal-proofs-audits-and-tests) over `{AssetBase_base, AssetBase_quote, V^Orchard, R^Orchard}`, equation (1) binds `Bundle_A` to `(+b, -q)` and a valid RedPallas Binding Signature under `bvk` binds `Bundle_B` to `(-b, +q)` plus any shielded `fee_pft`.
3. **Fixed `k = 11` geometry and exact gate equations.** `PricingCheck` uses domain size `k = 11` (`2,048` rows, 10 advice columns, 1 instance column, 10-bit lookup table, max degree 5, parametric `ConstraintSystem::blinding_factors()` blinding rows; ~680 estimated active rows), generation constant `const_field("asset_orchard.pricing_check.v2.0")`, and 11 public instance elements in `F_{q_P}`:
   `[AssetBase_base.x, AssetBase_base.y, AssetBase_quote.x, AssetBase_quote.y, cv_A_base.x, cv_A_base.y, cv_A_quote.x, cv_A_quote.y, n, d, pricing_claim_field]`
   where `pricing_claim_field = HashToPallasBase("postfiat.asset_orchard.v2.pricing_claim", pricing_claim_bytes)`. With private witnesses `(b, q, r_Ab, r_Aq, r, slack, d_minus_1, inv_b, inv_q, inv_n)`, `PricingCheck` MUST enforce:

```text
(P1) Positive range bounds (63-bit lookup decomposition + non-zero inverse; 32-bit for d, r, slack):
     b, q, n in [0, 2^63 - 1]
     b * inv_b - 1 = 0,   q * inv_q - 1 = 0,   n * inv_n - 1 = 0     // enforces b, q, n in [1, 2^63 - 1]
     d_minus_1 in [0, 2^32 - 1],   d - (d_minus_1 + 1) = 0           // enforces d in [1, 2^32]
     r in [0, 2^32 - 1],           slack in [0, 2^32 - 1]

(P2) R8 deterministic floor division (q = floor(b * n / d)):
     b * n - q * d - r       = 0
     r + slack + 1 - d       = 0
     // Exact integer non-overflow proof over F_{q_P} (q_P > 2^254):
     //   b*n <= (2^63 - 1)^2 < 2^126 << q_P
     //   q*d + r <= (2^63 - 1)*2^32 + (2^32 - 1) = 2^95 - 1 < 2^96 << q_P
     //   r + slack + 1 <= 2*(2^32 - 1) + 1 = 2^33 - 1 < 2^33 << q_P
     // Hence both equations hold over Z with zero modular wrap-around, implying 0 <= r <= d - 1.

(P3) Leg value commitments and generation constant:
     AssetBase_base in P*,  AssetBase_quote in P*
     cv_A_base  = [b]AssetBase_base + [r_Ab]R^Orchard
     cv_A_quote = [q](AssetBase_quote.x, -AssetBase_quote.y) + [r_Aq]R^Orchard
     fixed_gen_id = const_field("asset_orchard.pricing_check.v2.0")
```

Consensus additionally verifies R14's governed NAV/FX band (`abs(n*D - N*d) * 10,000 <= N*d * band_bps`, `1 <= d <= 2^32`, active FX reservation). Observers learn neither `(b, q)` nor any spent commitment or per-Action asset role.

### V2-3. Non-custodial swaps and leak removal

1. **Five-role PCZT swap protocol and 3-message commit-reveal RedPallas Binding Signature.** `asset-orchard-v2` replaces `v1.1`'s shared swap builder with five trust-minimized roles executed in two phases so local proving does not race the short signing expiry:
   - **Phase 1 — Local proving and symmetric proof verification (Creator, Party A, Party B):** The Creator populates chain domain, shared anchor (within `N = 512` blocks), governed R14 pricing claim, and canonical swap terms, leaving `expires_at_height` unset until proving and proof verification finish. Each party `p in {A, B}` independently verifies the R14 claim and agreed `(b, q)`, builds and proves `Bundle_p` locally (Party A also proves `PricingCheck` locally), and **symmetrically verifies the counterparty's Halo2 proof(s)** (Party A verifies `Bundle_B`; Party B verifies `Bundle_A`, `PricingCheck`, and equation (1)). Because neither Halo2 proofs nor equation (1) commit to `expires_at_height`, all proving and proof verification finish before any signing deadline starts.
   - **Phase 2 — Expiry lock and 3-message signing:** Once both parties confirm Phase 1 verification passed, the Creator stamps `expires_at_height = current_tip + Delta` (`Delta in {2, 3}` blocks, i.e., `4–6` seconds), fixing `sighash` and `bvk`. Each party signs only its own RedPallas `SpendAuthSig`s over `sighash` and executes the **3-message commit-reveal RedPallas Binding Signature** using private binding shares `bsk_p = sum_{i in Bundle_p}(rcv_i) mod r_P`:
     - *Message 1 (Party A -> Party B, Nonce Commitment):* Party A samples fresh CSPRNG nonce `k_A in F_{r_P}^*`, computes `R_A = [k_A]R^Orchard`, and sends `H_commit = BLAKE2b-256("PFOrchV2BSigCom_", sighash || repr_P(R_A))` to Party B.
     - *Message 2 (Party B -> Party A, Nonce Reveal):* Party B samples fresh CSPRNG nonce `k_B in F_{r_P}^*`, computes `R_B = [k_B]R^Orchard`, and sends `R_B` to Party A.
     - *Message 3 (Party A -> Party B, Reveal and Partial Signature):* Party A verifies `R_B in P*`, computes `R = R_A + R_B` (aborting if `R == O_P`), `c = RedPallasChallenge(R, bvk, sighash)`, and `s_A = (k_A + c * bsk_A) mod r_P`, and sends `(R_A, s_A)` to Party B. Party B verifies `R_A in P*`, `H_commit`, and `R != O_P`, computes `s_B = (k_B + c * bsk_B) mod r_P`, forms `s = (s_A + s_B) mod r_P`, and verifies canonical RedPallas `Verify(bvk, sighash, (R, s))`.
     - **Nonce safety and concurrent-session rules:** Committing to `R_A` before observing `R_B` is designed to block rogue-nonce and concurrent Wagner attacks without publishing `B_A = [bsk_A]R^Orchard`; formal unforgeability under adaptive corruption and concurrent sessions is a mandatory pre-mainnet gate under [V2-6.1](#v2-6-mainnet-launch-gates-formal-proofs-audits-and-tests). Nonces `(k_A, k_B)` MUST be single-use per `sighash` and zeroized immediately upon completion or abort. Any retry MUST sample fresh `Bundle_p` blinding scalars `rcv_i` and fresh CSPRNG nonces (requiring re-proving `Bundle_p` and `PricingCheck`); reusing `bsk_p` across concurrent or retried sessions is forbidden. Because interactive swaps require a `4–6` second signing deadline, cold-storage custodians participate in `tx_kind = 0x03` via an authorized hot trading delegate rather than offline air-gapped signing.
     - **Last-mover abort option:** In any 2-party signature without a trusted third party, Party B (upon receiving Message 3) holds a last-mover option to broadcast or withhold until `expires_at_height`. In institutional RFQ FX, assigning the quoting market maker as Party A and the taker as Party B prevents maker last-look against price moves, while post-proving `expires_at_height` caps taker free-option exposure to `4–6` seconds. Institutional gateways log Message 3 aborts against counterparty credit and API rate limits.
   - **Combiner (untrusted):** Assembles `Bundle_A`, `Bundle_B`, `PricingCheck`, optional `V2TransparentFeeSection`, and `(R, s)` into one canonical binary `V2Transaction` without accessing spend keys, note openings, or blinding scalars.
   - **Validator:** Verifies all three proofs, `Bundle_A.anchor == Bundle_B.anchor`, equations (1)–(2), `expires_at_height`, spend signatures, `(R, s)` under `bvk`, and R14.
2. **Removal of R18 public accounting records.** `accounting_inputs` and `accounting_outputs` are deleted; spent note commitments (`cmx`) MUST NOT appear on-chain.
3. **Single-bundle R24 private-primary actions without future-nullifier disclosure.** Because every custom asset (including NAVCoins) completes its 1-atom `tx_kind = 0x02` bootstrap deposit first, every private-primary issue and redemption (`tx_kind = 0x05`) executes inside one single-party `V2Bundle` paired with `V2PrimaryActionSection`, spending the paying note (`value_balance_in > 0`) and minting the new note via a `split_flag = 1` Action (`value_balance_out < 0`). The `v1.1` synthetic singleton Merkle tree, second `k = 15` proof, and future-nullifier disclosure are removed.
4. **v2 private withdrawals and removal of R23 disclosed withdrawals.** A `v2` private withdrawal (`tx_kind = 0x04`) is a single-party `V2Bundle` (`m >= 2`) with positive `value_balance_a = +withdraw_amount > 0` and a `V2WithdrawalPolicySection` bound into `policy_digest` and validated against R20, R22, and R39, paying `fee_pft` via `fee_mode = 0x00` or `0x01`. Disclosed withdrawals ([R23](#rule-r23), which publish `ak`, `nk`, and `rivk`) are omitted from `asset-orchard-v2` genesis and disabled on `asset-orchard-v1` at future governance activation height `R23_DISABLE_HEIGHT`.

### V2-4. Canonical binary wire format, digests, and DoS budgets

1. **Canonical binary wire schemas and `tx_kind` matrix.** `asset-orchard-v2` eliminates embedded JSON strings from consensus hashing. Every `v2` transaction uses fixed-width little-endian binary encoding with canonical 32-byte Pallas point compression, canonical RedPallas signatures (`s < r_P`, canonical `R`), and length-prefixed UTF-8 or byte strings `L(x) = u32_le(byte_len(x)) || x`. L1 ledger hashes (`genesis_hash`, `policy_hash`, `pricing_reserve_packet_hash`, `disclosure_hash`) use Post Fiat's native 48-byte `SHA3-384` width matching Part II; `chain_id` uses `L(chain_id)` matching Part II. `expires_at_height == 0` normatively means no expiry; when `expires_at_height > 0`, consensus MUST reject if `block_height > expires_at_height`. Consensus MUST reject trailing bytes or non-canonical encodings.

| Struct | Exact byte layout (in field order) | Canonical invariants |
| --- | --- | --- |
| `V2Action` (`916` B) | Non-witness core (`852` B): `nf_old[32]`, `rk[32]`, `cmx_new[32]`, `cv_net[32]`, `epk[32]`, `enc_ciphertext[612]`, `out_ciphertext[80]`; Witness (`64` B): `spend_auth_sig[64]` | `nf_old`, `cmx_new` canonical `F_{q_P}`; `rk`, `cv_net`, `epk` canonical `P*`; exact `612` B / `80` B ciphertexts |
| `V2Bundle` | `anchor[32]`, `enable_flags[1]`, `action_count[1]`, `actions[action_count]` (`916` B each), `proof_len[2]`, `proof_bytes[proof_len]` | `enable_flags <= 7`; `2 <= action_count <= 12` (and `in {2, 4, 8, 12}` on swaps); `1 <= proof_len <= 32,768`; `anchor` in `512`-block ring buffer |
| `V2TransparentFlowEntry` | `L(asset_id)`, `value_balance[8]` (`i64_le`) | Sorted ascending by `asset_id` UTF-8 bytes; no duplicates; `value_balance != 0`; `\|value_balance\| <= 2^63 - 1` |
| `V2TransparentFeeSection` | Non-witness core: `L(fee_payer)`, `fee_payer_nonce[8]` (`u64_le`); Witness: `L(fee_payer_sig)` | Present iff `fee_mode == 0x01` and `tx_kind != 0x02`; `fee_payer_sig` verifies under `fee_payer`'s L1 signing key over `sighash`; debits `fee_pft` |
| `V2DepositBurnSection` | Non-witness core: `L(burn_source)`, `burn_sequence[8]` (`u64_le`), `L(signed_burn_tx_bytes)`; Witness: `L(deposit_auth_sig)` | Present iff `tx_kind == 0x02`; validated under R19/R39; `deposit_auth_sig` MUST verify under `burn_source`'s L1 signing key over `sighash` |
| `V2BootstrapIssuanceOutput` | `L(asset_id)`, fixed `860` B: `amount[8]`, `g_d[32]`, `pk_d[32]`, `psi[32]`, `rcm[32]`, `epk[32]`, `enc_ciphertext[612]`, `out_ciphertext[80]` | Permitted only on `tx_kind == 0x02` with `bundle_count == 0`; `note_count(asset_id) == 0`; `amount == 1`; `g_d, pk_d, epk in P*`; `rcm != 0`; `note_seed` MUST NOT appear |
| `V2SwapPricingSection` | Non-witness core: `L(base_asset_id)`, `L(quote_asset_id)`, `cv_A_base[32]`, `cv_A_quote[32]`, `n[8]`, `d[8]`, `L(pricing_claim_bytes)`; Witness: `pricing_proof_len[2]`, `pricing_proof_bytes[pricing_proof_len]` | `pricing_claim_bytes = u64_le(route_epoch) \|\| u64_le(pricing_nav_epoch) \|\| pricing_reserve_packet_hash[48] \|\| L(reservation_id)`; `base_asset_id != quote_asset_id`; `1 <= n <= 2^63 - 1`; `1 <= d <= 2^32` |
| `V2WithdrawalPolicySection` | `L(recipient)`, `L(asset_id)`, `amount[8]`, `L(policy_id)`, `disclosure_hash[48]` | `1 <= amount <= 2^63 - 1`; MUST equal positive `value_balance` for `asset_id` |
| `V2PrimaryActionSection` | `L(route_id)`, `L(subscriber)`, `L(ethereum_recipient)`, `L(reservation_id)`, `subscription_nonce[8]`, `route_epoch[8]`, `policy_epoch[8]`, `policy_hash[48]`, `pricing_nav_epoch[8]`, `pricing_reserve_packet_hash[48]`, `mint_amount_atoms[8]`, `settlement_value_atoms[8]` | Validated under R24/R38/R39/R41; both atom fields in `[1, 2^63 - 1]`; requires both assets bootstrapped (`note_count >= 1`) |
| `V2Transaction` | `tx_version[2]` (`0x0002`), `tx_kind[1]`, `L(chain_id)`, `genesis_hash[48]`, `L(pool_id)`, `expires_at_height[8]`, `fee_pft[8]`, `fee_mode[1]`, `flow_count[2]`, `flows`, `has_fee_payer[1]`, `[fee_payer_sec]`, `bundle_count[1]`, `bundles`, `has_deposit_burn[1]`, `[deposit_burn]`, `issuance_count[1]`, `issuances`, `has_pricing[1]`, `[pricing]`, `has_policy[1]`, `[policy]`, `has_primary[1]`, `[primary]`, `has_binding_sig[1]`, `[binding_sig[64]]` | `pool_id == "asset-orchard-v2"`; `fee_pft >= min_fee_pft`; `fee_mode in {0x00, 0x01}`; counts and flags MUST satisfy the `tx_kind` matrix below |

**Normative `tx_kind` section presence matrix:**

| `tx_kind` | Transaction type | `flow_count` | `bundle_count` | `issuance_count` | `fee_mode` | `has_fee_payer` | `has_deposit_burn` | `has_pricing` | `has_policy` | `has_primary` | `has_binding_sig` | `expires_at_height` |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `0x01` | Shielded P2P transfer | `0` | `1` | `0` | `0` or `1` | `fee_mode` | `0` | `0` | `0` | `0` | `1` | `0` or `> 0` |
| `0x02` | Deposit (bootstrap: `0` bundles, `1` issuance, `0` flows; post-bootstrap / `PFT`: `1` bundle, `0` issuances, `1` flow) | `bundle_count` | `0` or `1` | `1 - bundle_count` | `1` | `0` | `1` | `0` | `0` | `0` | `bundle_count` | `0` or `> 0` |
| `0x03` | Governed NAV/FX swap | `0` | `2` | `0` | `0` or `1` | `fee_mode` | `0` | `1` | `0` | `0` | `1` | Mandatory `> 0` |
| `0x04` | Private withdrawal | `1` | `1` | `0` | `0` or `1` | `fee_mode` | `0` | `0` | `1` | `0` | `1` | `0` or `> 0` |
| `0x05` | Private-primary issue or redemption | `2` | `1` | `0` | `0` or `1` | `fee_mode` | `0` | `0` | `0` | `1` | `1` | `0` or `> 0` |

2. **`BLAKE2b-256` transaction tree digests (ZIP 244 / ZIP 246).** Every transaction ID, sighash, and witness-commitment digest uses `BLAKE2b-256` with an exact 16-byte ASCII personalization string. Section digests exclude authorizing witnesses (`spend_auth_sig`, `proof_bytes`, `pricing_proof_bytes`, `binding_sig`, `deposit_auth_sig`, `fee_payer_sig`) so `txid` and `sighash` are invariant under witness re-randomization. All gateway receipts, client idempotency keys, and FX reservations MUST key on witness-free `txid`; `batch_id` is strictly a block-log witness-commitment digest.

| Digest | 16-byte personalization | Preimage |
| --- | --- | --- |
| `header_digest` | `"PFOrchV2Header__"` | `tx_version \|\| tx_kind \|\| L(chain_id) \|\| genesis_hash[48] \|\| L(pool_id) \|\| expires_at_height \|\| fee_pft \|\| fee_mode` |
| `flows_digest` | `"PFOrchV2Flows___"` | `flow_count \|\| flows[0..flow_count]` |
| `fee_digest` | `"PFOrchV2FeePay__"` | `has_fee_payer \|\|` optional `V2TransparentFeeSection` non-witness core |
| `actions_digest` | `"PFOrchV2Actions_"` | `bundle_count \|\|` for each bundle: `anchor \|\| enable_flags \|\| action_count \|\|` all `V2Action` non-witness cores (`852` B each) |
| `deposit_digest` | `"PFOrchV2DepBurn_"` | `has_deposit_burn \|\|` optional `V2DepositBurnSection` non-witness core |
| `issuance_digest` | `"PFOrchV2Issue___"` | `issuance_count \|\| issuances[0..issuance_count]` |
| `pricing_digest` | `"PFOrchV2Pricing_"` | `has_pricing \|\|` optional `V2SwapPricingSection` non-witness core |
| `policy_digest` | `"PFOrchV2Policy__"` | `has_policy \|\|` optional `V2WithdrawalPolicySection` |
| `primary_digest` | `"PFOrchV2Primary_"` | `has_primary \|\|` optional `V2PrimaryActionSection` |
| `txid` (witness-free) | `"PFOrchV2TxId____"` | Concatenation of all 9 section digests above in table order |
| `sighash` (signed by `SpendAuthSig`, `BindingSig`, `deposit_auth_sig`, `fee_payer_sig`) | `"PFOrchV2SigHash_"` | Same 9 section digests as `txid` |
| `auth_digest` (witness commitment) | `"PFOrchV2Auth____"` | All `fee_payer_sig`, `deposit_auth_sig`, `proof_bytes`, `spend_auth_sig`, `pricing_proof_bytes`, and `binding_sig` in canonical wire order |
| `batch_id` (log-only witness digest) | `"PFOrchV2Batch___"` | `txid \|\| auth_digest` |

3. **Per-`k` CSPRNG `BatchVerifier` and fail-fast consensus rejection.** Nodes deterministically synthesize `VerifyingKey`s for `k = 12` Action and `k = 11` `PricingCheck` from unmodified upstream `halo2_proofs 0.3.2` at startup (R36) and assert pinned VK fingerprints. Before passing any proof to `BatchVerifier`, consensus MUST validate exact proof byte length (frozen per `m in 2..12` and `PricingCheck` under V2-6.4) and canonical `vesta::Affine` curve-point and `F_{q_P}` scalar encoding so malformed bytes fail deterministically prior to randomized batching. Consensus executes at most two `halo2_proofs::plonk::BatchVerifier` multi-scalar multiplications per block: one for all `k = 12` Action bundles and one for all `k = 11` `PricingCheck` proofs. Each `BatchVerifier` MUST sample fresh local per-validator CSPRNG randomness; deterministic block-header randomness is forbidden.
   - **Fail-fast block validation:** If either `BatchVerifier` fails, consensus MUST reject the entire block immediately without bisection.
   - **Proposer assembly:** Proposers assemble blocks from mempool-verified proofs. If a candidate batch fails `BatchVerifier`, bisection MUST obey a hard `<= 100 ms` wall-clock deadline (deferring unverified transactions rather than delaying block production) with linear fallback at subarray size `<= 4`.
4. **Mempool pre-proof admission, fee schedule, and DoS budgets.**
   - **Mempool pre-checks and rate limits:** Mempool nodes MUST run all cheap pre-proof checks—canonical binary framing, exact ciphertext lengths, `512`-block anchor membership, nullifier uniqueness, governance `asset_id` registry, R14 pricing band, equation (1), canonical proof encoding, and all signatures (`SpendAuthSig`, `BindingSig`, `deposit_auth_sig`, `fee_payer_sig`)—before Halo2 proof verification. Mempool verification uses micro-batched CSPRNG `BatchVerifier` on a bounded thread pool capped at `<= 2` unverified bundles per second per peer, with immediate peer eviction on invalid proofs.
   - **Action-proportional fee schedule (ZIP 317 style):** Let `logical_actions = sum(action_count_p) + 2 * has_pricing + issuance_count`. Every transaction MUST satisfy `fee_pft >= min_fee_pft = marginal_fee * max(2, logical_actions)` in native `PFT`, where `marginal_fee` is a governance parameter.
   - **Block caps and arity-aware swap throughput:** Maximum `12` Actions per bundle; placeholder `32,768`-byte upper bound per proof (tightened to exact measured `k = 12` / `k = 11` byte lengths before freeze); maximum `64` Actions across at most `16` Halo2 proofs per 2-second block. Because each governed swap consumes 3 Halo2 proofs and `m_A + m_B` Actions, one 2-second block admits up to 5 small swaps (`m <= 4`, 40 Actions, 15 proofs), 4 medium swaps (`m = 8`, 64 Actions, 12 proofs), or 2 maximum-arity swaps (`m = 12`, 48 Actions, 6 proofs).
   - **Unmeasured hardware targets (gated under V2-6.4):** Both `<= 150 ms` total block verification latency on reference 8-core validator hardware and local client proving latency for up to 12 Actions plus `PricingCheck` inside the 10–30 second RFQ settlement window MUST be measured via `orchard_proving_and_batch_budget.rs` before freeze.
5. **Epoch history checkpoint digest (Pasta-native Poseidon).** Using `P128Pow5T3` Poseidon over `F_{q_P}` ([Common encodings](#common-encodings)), each finalized epoch folds an `O(1)` rolling nullifier chain (`nullifier_chain_after = Poseidon("postfiat.asset_orchard.v2.nf_chain", nullifier_chain_before, nf_i)` in canonical block and action order) into:

```text
checkpoint_digest = Poseidon("postfiat.asset_orchard.v2.checkpoint",
    epoch_id, prev_checkpoint_digest, commitment_root_after, nullifier_chain_after, cumulative_actions)
```

This checkpoint serves as a deterministic non-IVC audit-log commitment; succinct recursive double-spend IVC in a future upgrade would additionally require an indexed or sorted nullifier Merkle tree.

### V2-5. Quantum recoverability, institutional keys, and recipient checks

1. **ZIP 212 seed-derived randomness and ZIP 2005 / ZIP 226 quantum-recoverable plaintexts.** Every `V2Action` and `V2BootstrapIssuanceOutput` carries `epk[32]`, exact `612`-byte `enc_ciphertext`, and exact `80`-byte `out_ciphertext`:
   - **Incoming encryption (`enc_ciphertext`, `612` B):** Plaintext is `596` bytes: `leadByte[1] (0x04) || d[11] || value[8] || asset_base[32] || note_seed[32] || memo[512]`, where `leadByte = 0x04` is distinct from non-ZSA ZIP 2005 `0x03`. Symmetric key `K_enc = BLAKE2b-256("PFOrchV2KDF_____", shared_secret[32] || epk[32])` over Pallas ECDH `shared_secret`, encrypted with ChaCha20Poly1305 using 12-byte zero nonce `[0u8; 12]` and empty AAD `""` (`596 + 16 = 612` B, matching Zcash Protocol Specification §5.4.4.4).
   - **Outgoing encryption (`out_ciphertext`, `80` B):** Encrypts `pk_d[32] || esk[32]` (`64 + 16 = 80` B) with ChaCha20Poly1305 (zero nonce, empty AAD) under `ock = PRF^{ock}(ovk, cv^net, cmx, epk)` per Zcash Protocol Specification §5.4.2 and ZIP 224/226/230, using `cv^net = [1]AssetBase` for Bootstrap outputs.
   - **Diversified base and ZIP 212 / ZIP 2005 randomness:** `g_d = DiversifyHash(d)` uses infallible simplified-SWU `PallasHashToCurve("postfiat.asset_orchard.v2.diversify", d)`, falling back to `PallasHashToCurve("postfiat.asset_orchard.v2.diversify_fallback", [0x00])` if the map hits `O_P`. Following ZIP 212 and Zcash Protocol Specification §4.7.3 (with ZIP 2005 quantum-recoverable bindings), `(esk, rcm, psi)` MUST be derived deterministically from `note_seed[32]` and `rho`:
     `esk = ToScalar(PRF^{expand}_{note_seed}([0x04] || I2LEOSP_{256}(rho)))`,
     `rcm = ToScalar(PRF^{expand}_{note_seed}([0x05] || I2LEOSP_{256}(rho)))`,
     `psi = ToBase(PRF^{expand}_{note_seed}([0x09] || I2LEOSP_{256}(rho)))`.
   - **Post-quantum migration path (ZIP 2005):** If Pallas/Vesta discrete-log assumptions weaken, governance sets `enable_orchard_spends = false` and activates a post-quantum hash-based recovery proof into the isolated PQ pool. Following ZIP 2005, the recovery proof MUST prove knowledge of the recipient's **spending key `sk`** (never transmitted in `enc_ciphertext` and unknown to the note sender) deriving `(ask, nk, rivk)` via `PRF^{expand}_{sk}` and matching the committed note's `(pk_d, cmx)` and unspent nullifier, mapping each registered `AssetBase` bijectively to its canonical `asset_id` for cross-pool turnstile reconciliation. Proving knowledge of `note_seed` alone is forbidden because `note_seed` is known to the sender and encrypted under Pallas ECDH.
2. **Mandatory recipient and outgoing-auditor validation.**
   - **Incoming (`ivk`) decryption:** Upon trial decryption of any `v2` note, a wallet MUST check `epk in P*`, verify `leadByte == 0x04`, verify that `asset_base` is a canonical non-identity governance-registered Pallas point (refreshing the local asset registry from finalized state before rejecting an unfamiliar `asset_base`), derive `g_d = DiversifyHash(d)`, recompute `(rcm, esk, psi)` from `note_seed`, verify `epk == [esk]g_d` (ZIP 212), and verify that `NoteCommit^{OrchardZSA}` matches on-chain `cmx`. Any failing note MUST be rejected and MUST NOT be credited as spendable balance.
   - **Outgoing (`ovk`) audit decryption:** Read-only compliance clients holding a Unified Full Viewing Key MUST recompute `ock`, decrypt `(pk_d, esk)`, recover `enc_ciphertext` using `shared_secret = [esk]pk_d`, and run the exact same `leadByte`, `asset_base`, `epk == [esk]g_d`, and `NoteCommit^{OrchardZSA} == cmx` checks before accepting an outgoing audit record.
3. **Hardened ZIP 32 HD keys, Zcash Protocol Spec §4.2.3 key derivation, and Bech32m ZIP 316 keys.** Wallets MUST derive spending keys along hardened ZIP 32 paths `m / 32' / 8080' / account'` (non-hardened derivation is forbidden). From spending key `sk`, wallets derive:
   - `ask = ToScalar(PRF^{expand}_{sk}([0x06]))` (rejecting `ask == 0`; computing `ak = [ask]SpendAuthG`; if `sign(ak) == 1`, negating `ask := -ask mod r_P` and `ak := -ak` per Zcash Protocol Specification §4.2.3 so `sign(ak) == 0`);
   - `nk = ToBase(PRF^{expand}_{sk}([0x07]))`, `rivk = ToScalar(PRF^{expand}_{sk}([0x08]))`;
   - `(dk, ovk)` from `fvk = (ak, nk, rivk)` via `PRF^{expand}_{rivk}([0x82] || repr_P(ak) || I2LEOSP_{256}(nk))` (Zcash Protocol Specification §4.2.3 / §5.4.2).
   Keys and addresses MUST use Post Fiat Bech32m human-readable parts distinct from Zcash (raw hex key exports are forbidden): `pfsk` / `tpfsk` (mainnet / testnet spending keys), `pf` / `tpf` (ZIP 316 Unified Payment Addresses using receiver typecode `0x04`), `pfufvk` / `tpfufvk` (Unified Full Viewing Keys), and `pfuivk` / `tpfuivk` (Unified Incoming Viewing Keys).

### V2-6. Mainnet launch gates: formal proofs, audits, and tests

No live mainnet capital MAY enter `asset-orchard-v2` until all four assurance gates pass and are published:

1. **Formal DAP security model and reduction proofs.** Published formal security proofs with explicit adversarial oracles (adaptive key corruption, concurrent 3-message signing sessions, deposit/bootstrap queries, and formal public leakage projection) covering the composite protocol (Tier-1 Action `k = 12`, Bootstrap Transparent Issuance Output, `deposit_auth_sig` binding, Tier-2 `PricingCheck` `k = 11`, `IK-CCA` key-privacy of `enc_ciphertext`, and the 3-message commit-reveal RedPallas Binding Signature—including Halo2 knowledge-soundness against rogue keys in plain additive Schnorr) under three games:
   - **Ledger Indistinguishability (`L-IND`):** Conditioned on the explicit public leakage profile (transparent flows, `fee_pft`, `fee_mode`, optional `V2TransparentFeeSection` `fee_payer` and `fee_payer_nonce`, `V2DepositBurnSection`, `tx_kind`, public R14 pricing claims, standardized swap arities `{2, 4, 8, 12}` and leg direction, single-use 1-atom Bootstrap Issuance openings, and R22/R39/R41 compliance predicates), no polynomial-time adversary distinguishes two valid transaction sequences with identical public projections.
   - **Transaction Non-Malleability (`TR-NM`):** No polynomial-time adversary produces a distinct valid witness-free `txid` spending an honest note, redirecting a `tx_kind = 0x02` deposit burn, or altering bound ciphertexts (`epk`, `enc_ciphertext`, `out_ciphertext`), recipients, or pricing claims without the holder's or burn sender's signing key.
   - **Multi-Asset Governed Balance (`BAL`):** For every registered asset `a`, let `V_unspent(a)` be the total value of all valid unspent shielded notes of asset `a` extractable from the adversary's proofs and witnesses. No polynomial-time adversary causes `egress_total_a + V_unspent(a) > ingress_total_a` (ruling out both turnstile underflow and silent in-pool counterfeiting before withdrawal) or settles a governed swap (`tx_kind = 0x03`) violating R8/R14 pricing bounds beyond negligible probability. Multi-asset `tx_kind = 0x01` transfers preserve per-asset conservation `egress_total_a + V_unspent(a) <= ingress_total_a` without enforcing R14 pricing bands.
2. **Halo2 and Pasta cryptographic parameter review (Halo IACR 2019/1021).** Independent review against the full Halo paper covering Pallas/Vesta 255-bit curve security (~126-bit Pollard-rho and endomorphism bound), `Challenge255` 255-bit BLAKE2b Fiat-Shamir soundness, parametric `ConstraintSystem::blinding_factors()` adequacy, and unmodified upstream `halo2_proofs 0.3.2` per-`k` `BatchVerifier` integration.
3. **All 3 required independent external security reviews (`3 of 3` passed).**
   - Independent specification fact-check verifying every V2-2 gate equation, V2-4 wire schema, cross-implementation Rust/JS/Python test vector, and code-to-spec conformance.
   - Independent Rust implementation review covering `crates/asset_orchard_v2`, `crates/privacy_orchard`, `crates/node` state transitions, binary `BLAKE2b-256` codecs, and the 3-message commit-reveal PCZT signing and combining state machine (explicitly auditing nonce zeroization and concurrent-session defenses).
   - Independent Halo2 constraint-soundness audit covering every gate, lookup table, and copy constraint in both the `k = 12` Action circuit (including Post Fiat's ZIP 226 ZSA extensions) and `k = 11` `PricingCheck` circuit.
4. **Regression closure, hardware benchmarks, test vectors, and clean-slate testnet record.**
   - Published cross-implementation Rust, JS, and Python golden test vectors for every `V2Transaction` kind, `BLAKE2b-256` tree digest, `NoteCommit^{OrchardZSA}`, `DeriveNullifier`, and 3-message Binding Signature.
   - Passing state-level consensus regressions closing all four `v1.1` gaps: duplicate-nullifier replay across every spend path (R15), previously recorded output commitment from an otherwise fresh spend (R16), active validator proposer refusal (R37), and Solana exit-backing reconciliation across private-primary transitions (R38).
   - Measured 8-core validator hardware benchmarks (`orchard_proving_and_batch_budget.rs`) locking exact `Circuit::synthesize` row counts, exact per-`m` `k = 12` and `k = 11` canonical proof byte sizes, client swap proving time inside the 10–30 second quote window, and `<= 150 ms` block verification latency across the two `BatchVerifier` calls.
   - Recorded live multi-validator execution of plain P2P transfers, native `PFT` deposits, 1-atom bootstrap and post-bootstrap custom-asset deposits, odd-lot two-bundle PCZT swaps (including `PFT`-leg swaps), private-primary issue and redemption, and `v2` private withdrawals on a clean-slate `asset-orchard-v2` testnet before mainnet genesis.

---

## Part II — Appendix A: Legacy `asset-orchard-v1` devnet-2 baseline

Everything below documents the **deprecated `asset-orchard-v1` (`v1.1`) devnet-2 protocol on `public/main`** (pinned to commit `cd480946c5ea48a96d1ca20aafbcfe77341dc210`, verified unchanged in `crates/privacy_orchard` through `42cdd44e0`). It is strictly prohibited from mainnet capital and is retained solely for devnet-2 archive replay, existing devnet-2 wallet compatibility, and withdrawal-only sunset once `asset-orchard-v2` activates.

R1–R25 and R38–R41 specify `v1.1` protocol and ledger rules. R26–R28 specify historical and debug behavior. R29–R37 bind their named builders, governance, clients, and services (with full client wire procedures in [orchard-private-payments-v1-wallet-format.md](orchard-private-payments-v1-wallet-format.md)). Validators use the [activation tables](#actions-state-and-activation), [state transitions](#pool-state-and-transitions), and [wire specification](#wire-specification). A dagger (†) marks an opt-in test.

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

**Vendored Halo2 0.3.2 provenance (on `public/main`).** `third_party/halo2_proofs` pins upstream `zcash/halo2` (`halo2_proofs 0.3.2`) at immutable commit `f6200adaa6ca064d8d2eaa6fcc5e2671232d7249` (`third_party/halo2_proofs/PROVENANCE.md`). The normalized diff checked by `scripts/verify-vendored-halo2` is 361 lines (12,958 bytes, SHA-256 `d51e2e6edaa55be0910f4a72b1fd66ef9f634f9037437247ab3d25f6eb0d7a73`) and is limited to: bounded serialization and reconstruction of pinned verifier-key assembly (`src/plonk.rs`, `src/plonk/keygen.rs`, `src/plonk/permutation.rs`, `src/plonk/error.rs`); one crate-level lint compatibility attribute (`src/lib.rs`); one whitespace-only cleanup (`src/multicore.rs`); and the optional `halo2_legacy_pdqsort` compatibility feature (`Cargo.toml`, SHA-256 `63c2f431c3bfd6b44fee7a4caf980a332edbb5d7ca7a49fe1b12801a59dbaa15`). No proving algorithm, verifier equation, Fiat-Shamir transcript, field, curve, or proof encoding is modified. This vendored patch applies solely to the deprecated devnet-2 `asset-orchard-v1` baseline and is retired in `asset-orchard-v2` ([V2-2](#v2-2-circuit-statements-and-gate-constraints)), which uses unmodified upstream `halo2_proofs 0.3.2`.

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
