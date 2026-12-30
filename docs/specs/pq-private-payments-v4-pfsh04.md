# PFSH04: Post-Quantum Private Payments Specification

| Field | Value |
|---|---|
| Protocol ID | `PFSH04` (inner magic `"PFSH04" ‖ auth_kind_0 ‖ auth_kind_1`, outer `PFPQ` version `2`) |
| Baseline | `postfiatl1v2@630af73f9` (historical PFSH03 comparison) |
| Status | **SPEC ONLY / NOT YET IMPLEMENTED** at `db159c4e1`. All requirements below describe a proposed successor unless explicitly identified as PFSH03 behavior. |
| Compatibility | Wire-breaking against PFSH03. New pool domain and genesis-frozen parameters. PFSH03 bodies stay decodable and replayable; Phase 1 changes (§7.3) are wire-compatible and replay-identical. |
| Authors | Claude Fable 5.2 × GPT Astra 6.3, PM-adjudicated (Appendix A) |

`‖` joins raw bytes. `LEn` and `BEn` encode unsigned n-bit integers in little- and big-endian order. `byte(i)` is one byte. ASCII literals have no length or terminator. Hex is for display. `SHAKE256(m, 48)` returns 48 bytes. MUST and SHOULD follow RFC 2119. Historical line numbers refer to the comparison commit. The implementation table uses `db159c4e1`. Round 34 uses the source pins in `formal/lean/PFSH02/lean-check.toml`. Projections are estimates.

## 1. Executive Summary

The [Hinoki decision](https://postfiat.org/blog/hinoki-private-payments-decision/) fixes the payment statement as the interface. The proof system behind it is versioned. Validators budget verification time for the whole block, replacing the 50 ms limit per proof.

PFSH04 retains PFSH03 settlement and initially uses binary-tower Binius over a fixed χ-only SHAKE256 circuit. Six changes follow.

1. **Spend authorization moves in-circuit.** A slot-separated SHAKE256 MAC replaces two on-chain ML-DSA-65 keys and signatures (`10,522 B`), ends spend-key linkage, and deletes the 256-key ring. External ML-DSA-65 survives only as an opt-in custody address type and on public Shield deposits.
2. **The soundness claim is re-based** on classical ROM round-by-round soundness in the Johnson/BCIKS20 regime plus an independent clean-room verifier. `Peel(M)`, Theorem 2A and Appendix A.4 leave the ship gate. Quantum security is stated as conjectural.
3. **Each input carries its own anchor**, so two notes from different tree epochs are jointly spendable. Trees stay per-asset, depth 24.
4. **PFSH04 Exits survive temporary stops.** Only final events start irreversible wind-down. A bounded freeze and shared outflow limit protect reserves.
5. **Hash boundary.** Only the proof compiler uses SHA-512. Pool hashes and key derivation use SHAKE256 and KMAC256. Shield keeps the existing L1 account ID.
6. **Viewing keys exist.** Independent KMAC256 branches give incoming, full and outgoing viewing keys with zero spend authority.

### 1.1 PFSH03 (`630af73f9`) vs PFSH04

| Dimension | PFSH03 @ `630af73f9` | PFSH04 (proposal) |
|---|---|---|
| Max proof | `136,828 B` structural (`135,340 B` measured fixture) | `137,868 B` structural |
| Payment (Internal/Exit) | `149,582 B` measured; `151,070 B` structural max | `141,732 B` structural max (`auth_kind = 0`) |
| Max archived Shield | `157,102 B` (`2,898 B` headroom) | `147,764 B` default (`12,236 B` headroom); `158,286 B` all-custody (`1,714 B` headroom under `160,000 B`) |
| External spend auth bytes | `10,522 B` (2 keys + 2 signatures) | `0 B` (`auth_kind = 0`); `+5,261 B` per `auth_kind = 1` input |
| Circuit | 56 Keccak-f[1600] perms, `447,014` active rows, 28 packed subrows | 58 perms, `462,528` active rows, 29 packed subrows; same `2^19` domain |
| Committed matrix | `M_K = 163` rows, `748 B` opened column | `M_K = 168` rows, `768 B` opened column |
| PCS parameters | `n = 2^21`, `t = 52`, `D = 565`, 20-bit grinding | unchanged (pre-freeze option: `n = 2^16`, `t = 82`, §2.5) |
| Native proving | `24.62 s` 1-core / `2.71 s` 16-thread PFSH03 benchmarks (`26.73 s` / `2.89 s` historical PFSH02) | *projected* `+2.67%` width scaling (`≈ 25.28 s`) / `+3.47%` active-row scaling (`≈ 25.47 s`) from `24.62 s` |
| Prover RAM | `≈ 360 MiB` peak in live sumcheck arrays | Two-pass measurement in §7.1 |
| Validator verification | `20.89 ms` 1-core PFSH03 benchmark (`21.44–21.88 ms` PFSH02); gate `< 50 ms` | whole-block budget, two fewer ML-DSA checks for `auth_kind = 0` |
| Soundness posture | "~126-bit QROM" resting on bespoke `Peel(M)` + Theorem 2A; Lean theorems that restate hypotheses | Classical ROM/BCS RBR in the Johnson regime, externally reviewed; quantum conjectural (CMS19, no grinding credit); clean-room verifier |
| Spend authorization | External ML-DSA-65 per input; `pk_in` on chain; spends by one address are linkable | In-circuit MAC, unlinkable; opt-in linkable ML-DSA custody kind |
| Wallet scanning | Up to `O(outputs × 256)` trial decapsulations (early-exit on ring match) | `O(outputs)`: one decapsulation per output per live scope |
| Pool topology | Per-asset depth-24; one shared anchor; both inputs must share an epoch | Per-asset depth-24; independent `anchor_0`, `anchor_1`; 56-bit `u64` positions |
| Nullifier | `SHAKE256(0x02 ‖ r_pk ‖ Coin)`; uniqueness relies solely on global commitment uniqueness | `SHAKE256(0x02 ‖ nk ‖ LE64(pos) ‖ Coin)`; position-bound plus retained commitment uniqueness |
| Exit liveness | Blocked by NAV halt, route expiry or non-`ACTIVE` bucket | Never depends on route, NAV or bucket liveness |
| Impaired bucket | Shielded holders trapped | Exit credits the public trustline 1:1; impairment shared pari passu |
| Freeze | Quorum `min(n, floor(5n/6)+1)` (6 of 6); renewable without limit | Quorum `ceil(5n/6)` (5 of 6); ≤ `604,800` blocks; 1 renewal; equal cooldown |
| Blast radius | Reserve bound only | Shared 14,400-block limit with a per-Exit fee allowance (§5.6) and a launch reserve ceiling |
| Hash/KDF boundary | SHA-512 (compiler) + SHA-384 (`tx_ctx`, auth digests, KDFs) + SHAKE256 (notes) | SHA-512 (compiler only) + SHAKE256/KMAC256 (pool) |
| Envelope KDF | Two truncated HMAC-SHA-384 calls | One KMAC256 SP 800-227 combiner, ACVP vectors |
| Viewing keys | None; all secrets from one spend seed | `ivk = dk`, `fvk = (A, dk, nk)`, independent `ovk` |

The PFSH03 fixture measures `135,340 + 14,170 + 72 B` (`docs/specs/pq-private-payments-integration.md:631`). Payment and archived Shield maxima each shrink by `9,338 B`. The new payment maximum undercuts the fixture by `7,850 B`.

## 2. Wire Format & Circuit Arithmetization

### 2.1 Circuit rows

Mint is positive only in Shield and required there. Exit is positive only in Exit mode and required there. They can never both be positive. Before checking the balance, reject an exit amount plus inner fee above `2^64 − 1`.

The circuit extends the PFSH03 relation (`tools/pft-binius-shielded-pq/rust-prover/src/circuit.rs:25-61`) by two permutations and 768 private bits. Each Keccak-f[1600] permutation costs 7,680 rows (24 rounds × 320 χ rows).

| Component | PFSH03 rows | PFSH04 rows |
|---|---:|---:|
| Keccak-f[1600] permutations × 7,680 | 56 → `430,080` | 58 → `445,440` |
| Depth-24 multiplexers (`2 × 24 × 192`) | `9,216` | `9,216` |
| Sibling witnesses (`2 × 24 × 128`) | `6,144` | `6,144` |
| Dummy gating (`64 + 384`) | `448` | `448` |
| Conservation adders (`64 + 65 + 64 + 65`) | `258` | `258` |
| Private witness at 5 bits/row | `ceil(4,338/5) = 868` | `ceil((4,338 + 768)/5) = 1,022` |
| **Active rows** | **`447,014`** | **`462,528` ≤ `2^19 = 524,288`** |

Permutation inventory (58, ordered): slots `0, 1` each take four permutations (`A_i`, `Coin_i`, `SN_i`, `auth_i`, 8 total); outputs `0, 1` take two coin commitments (`C_out0`, `C_out1`); slots `0, 1` each take 24 Merkle path compressions (`48` total). Six permutation outputs are constrained to public statement fields (`SN_0`, `SN_1`, `C_out0`, `C_out1`, `auth_0`, `auth_1`, extending `circuit.rs:563-579`). The `768` new private bits append directly after PFSH03's `4,338` private bits (`circuit.rs:208-247`): `auth_root_0` at private bit offsets `4,338..4,722` and `auth_root_1` at `4,722..5,106` (`5,106` private bits total). Position packing (§3.4) reuses the path bits and public epoch without extra rows. Scalar constraints are batched in canonical `alpha`-power order (`circuit.rs:547-861`, `2,270,864` total, max degree `2,270,863`): `2,227,200` Keccak (`58 × 24 × 1,600`), `2,304` public-output bits (`6 × 384`), `36,864` Merkle multiplexers, `384` dummy value, `2,304` dummy root, `1,356` conservation adders, `2` dummy-kind constraints (`is_dummy_0 · k_0 = 0`, `is_dummy_1 · k_1 = 0`), and `450` wind-down self-change constraints (`wind_down · v_out1 = 0` [64], `wind_down · is_dummy_0 = 0` [1], `wind_down · (1 − is_dummy_1) = 0` [1], `wind_down · (A_out0 − A_in0) = 0` [384]; §5.2–§5.3), all wired on existing witness bits with zero added rows.

Packing: `ceil(462,528 / 16,384) = 29` subrows per polynomial (PFSH03: 28, `circuit.rs:61`). The committed matrix has

```
M_K = 5(29) + 5 + 2 + 16 = 168 base-field rows      (PFSH03: 5(28) + 5 + 2 + 16 = 163)
      witness  RS-mask  G1  sumcheck-2 masks
extension-field rows per column = 2  (b_pcs, b_prox; 48 B each)
opened column width = 4(168) + 96 = 768 B           (PFSH03: 4(163) + 96 = 748 B)
degree bound D = H + t + 1 = 512 + t + 1            (PFSH03 and baseline: 565)
```

Row constants follow `binius_pcs.rs:93-98`; `D` follows `binius_pcs.rs:86`.

### 2.2 Proof serialization

The canonical public statement is 467 bytes, in this order.

`anchor_0[48] ‖ anchor_1[48] ‖ LE32(epoch_0)[4] ‖ LE32(epoch_1)[4] ‖ k_0[1] ‖ k_1[1] ‖ wind_down[1] ‖ SN_0[48] ‖ SN_1[48] ‖ C_out0[48] ‖ C_out1[48] ‖ LE64(v_mint)[8] ‖ LE64(v_unshield)[8] ‖ LE64(fee)[8] ‖ ctx[48] ‖ auth_0[48] ‖ auth_1[48]`

In the initial hash, place the 32-byte prefix immediately after `0x00 ‖ "PFSH04ST"` and before the 467-byte statement. It consists of the eight-byte proof selector followed by six LE32 parameters. Use interpolation width `H`, proof tree height `h`, query count `t`, degree bound `D`, work bits and committed base-field rows `M_K`. The baseline prefix is `"PFSHPK01" ‖ LE32(512) ‖ LE32(21) ‖ LE32(52) ‖ LE32(565) ‖ LE32(20) ‖ LE32(168)`. Its 32 bytes are shown in hex.

```
50 46 53 48 50 4b 30 31  00 02 00 00  15 00 00 00
34 00 00 00  35 02 00 00  14 00 00 00  a8 00 00 00
```

The verifier reconstructs the prefix from the selected parameters (§7.4). It adds no payment bytes. [Appendix B](#appendix-b-byte-conventions) defines the field, column, proof and transcript encodings. Shared PFSH04 transcript vectors MUST be frozen before activation.

The fixed proof takes 5,676 bytes for the selector (8), root (48), 116 extension scalars (5,568), nonce (48) and two counts (4). Add two vectors of `D` extension elements, `c` opened columns and `s` siblings.

```
P(t, c, s) = 5,676 + 96(513 + t) + 768c + 48s
s_max      = 2^j + (h - j - 1)t,   j = ceil(log2(t)),  h = log2(n)
```

`c ≤ t` counts distinct queried columns. Consensus bounds use the structural maximum `c = t`, `s = s_max`.

| | `t` | `h` | `s_max` | `96(513+t)` | Columns | `48·s_max` | **Max proof** |
|---|---:|---:|---:|---:|---:|---:|---:|
| PFSH03 (`59,916 + 748c + 48s`) | 52 | 21 | 792 | `54,240` | `748 × 52 = 38,896` | `38,016` | **`136,828 B`** |
| PFSH04 baseline | 52 | 21 | 792 | `54,240` | `768 × 52 = 39,936` | `38,016` | **`137,868 B`** |

### 2.3 Payment and archived Shield byte decomposition

Inner body, in wire order. PFSH03 offsets are `wire.rs:26-42` and `crates/types/src/pq_payment.rs:8-18`.

| Inner field | PFSH03 B | PFSH04 B |
|---|---:|---:|
| Magic (`"PFSH03\0\0"` / `"PFSH04" ‖ k_0 ‖ k_1`) | 8 | 8 |
| `anchor` / `anchor_0 ‖ anchor_1` | 48 | 96 |
| `v_mint`, `v_unshield` (LE64 each) | 16 | 16 |
| `unshield_dest` | 32 | 32 |
| `fee` (LE64) | 8 | 8 |
| `SN_0 ‖ SN_1` | 96 | 96 |
| `C_out0 ‖ C_out1` | 96 | 96 |
| `env_0 ‖ env_1` (`2 × 1,670`) | 3,340 | 3,340 |
| `pk_in0 ‖ pk_in1` (`2 × 1,952`) | 3,904 | — |
| `sig_in0 ‖ sig_in1` (`2 × 3,309`) | 6,618 | — |
| `auth_0 ‖ auth_1` | — | 96 |
| Optional custody `pk_i ‖ sig_i` for each `k_i = 1` in slot order | — | `5,261·(k_0 + k_1)` |
| `proof_len` (LE32) | 4 | 4 |
| **Inner prefix** | **`14,170`** | **`3,792 + 5,261·(k_0 + k_1)`** |

`3,792 = 14,170 − 10,522 + 96 + 48`. Totals for `k_0 = k_1 = 0` follow.

| Layer | PFSH03 B | PFSH04 B |
|---|---:|---:|
| Inner prefix | `14,170` | `3,792` |
| Max proof | `136,828` | `137,868` |
| Max inner body | `150,998` | `141,660` |
| Fixed outer `PFPQ` header (`4+1+1+1+48+8+8+1`) | `72` | `72` |
| **Max payment (Internal/Exit, default `k = 0,0`)** | **`151,070`** | **`141,732`** |
| Shield account fields (`20 + 8 + 1,952`) + ML-DSA-65 signature (`3,309`) | `5,289` | `5,289` |
| Max raw Shield (default `k = 0,0`) | `156,359` | `147,021` |
| Archive framing (`408 + 1 + 334`) | `743` | `743` |
| **Max archived Shield (default `k = 0,0`)** | **`157,102`** | **`147,764`** |
| Headroom under `160,000 B` (default `k = 0,0`) | `2,898` | `12,236` |

The archive framing is the 408-byte detached reference, one multi-payment byte, and `PQ_REHEARSAL_ARCHIVE_OVERHEAD = 334` (`crates/types/src/shielded_bridge_governance.rs:228`, `crates/types/src/pq_proof_quota.rs:288-306`, `docs/specs/pq-proof-block-quota-v1.md:32`). PFSH04 default overhead above the proof is `3,792 + 72 + 5,289 + 743 = 9,896 B`. `ARCHIVE_LIMIT` stays `160,000` (`pq_payment.rs:8`); `INNER_LIMIT` becomes `141,660 + 5,261·(k_0 + k_1)`.

**Version dispatch.** At the block height, select the verifier by (outer version, inner magic, proof selector). The baseline tuple is `(2, "PFSH04", "PFSHPK01")`. Dispatch uses the first six bytes of the eight-byte inner magic. The last two are authorization kinds `k_0` and `k_1`. Each new proof engine needs a distinct selector and an activation height. Validators MUST reject unknown, mismatched, premature or retired tuples without fallback. Keep historical readers for replay. [Appendix B](#appendix-b-byte-conventions) defines the fields. The old eight-byte epoch field now holds the two read epochs (§3.6).

**Custody inputs.** Parsers MUST reject `k_i ∉ {0, 1}`. Between `auth_0 ‖ auth_1` and `proof_len`, insert `pk_i` (1,952 bytes) then `sig_i` (3,309 bytes) for each kind 1 slot, in order from slot 0 to slot 1. Shield still permits real and dummy inputs together (`payment.rs:270-274,352-365`). Standard wallets use two dummies.

| Inputs with `auth_kind = 1` | Max payment B | Max archived payment B | Max archived Shield B |
|---:|---:|---:|---:|
| 0 | `141,732` | `142,475` | `147,764` |
| 1 | `146,993` | `147,736` | `153,025` |
| 2 | `152,254` | `152,997` | `158,286` |

All baseline rows fit `160,000 B`. Dummy inputs MUST use `k_i = 0`, enforced in-circuit by `is_dummy_i · k_i = 0` (§3.1).

### 2.4 Baseline parameter set (locked)

| Parameter | Value |
|---|---|
| Interpolation width `H` | 512 (`field.rs:23-24`) |
| Code length `n`, Merkle height `h` | `2^21`, 21 |
| Queries `t` | 52 |
| Degree bound `D` | 565; rate `ρ = 565 / 2^21 ≈ 2^-11.86` |
| Grinding | 20 bits, 384-bit nonce, attempt cap `2^27` |
| Extension field | 384-bit (`GF(2^32)` degree-12 tower) |
| Max proof / default (`k=0,0`) payment / default archived Shield | `137,868 B` / `141,732 B` / `147,764 B` (all-custody Shield: `158,286 B`) |
| Archive cap | `160,000 B` (`12,236 B` default / `1,714 B` all-custody headroom) |

**Query sampler capacity.** The C4 oracle call emits 1,536 bits: 24 reserved for the 20-bit grinding check and `1,512` for indices (`binius_pcs.rs:281-337`). At 21 bits per index the capacity is `floor(1512/21) = 72` queries. Any `t > 72` at `n = 2^21` requires a versioned compiler change.

### 2.5 Pre-freeze external-review candidate (locked evaluation option)

One alternative set is recorded for evaluation by the external reviewers before parameter freeze. It is not a second shipping mode: exactly one set is frozen into genesis (§7.4).

| | Baseline | Candidate |
|---|---|---|
| `H`, `n`, `t` | `512`, `2^21`, `52` | `512`, `2^16`, `82` |
| `D`, rate `ρ` | 565, `≈ 2^-11.86` | 595, `≈ 2^-6.78` |
| `s_max` | `64 + 14·52 = 792` | `128 + 8·82 = 784` |
| Max proof | `137,868 B` | `5,676 + 57,120 + 62,976 + 37,632 = 163,404 B` |
| Default (`k=0,0`) max payment | `141,732 B` | `167,268 B` |
| Default (`k=0,0`) max archived Shield | `147,764 B` (`158,286 B` at `k=1,1`) | `173,300 B` (`173,272 B` archived payment at `k=1,0`) |
| Archive cap / launch (`P=4`) / max (`P=16`) block bytes | `160,000` / `640,000` / `2,560,000 B` | `176,000` / `704,000` / `2,816,000 B` (`2,700 B` Shield headroom) |
| Default inner limit (`k = 0,0`) | `141,660 B` | `167,196 B` |
| Commitment work | 1× | `32×` less (`2^21 / 2^16`) |
| Classical unique-decoding + grinding floor | `71.98` bits | `100.93` bits |
| Sampler bits used of `1,512` | `52 × 21 = 1,092` | `82 × 16 = 1,312` |
| Johnson-regime per-attempt error at `1.5·sqrt(ρ)` | `≈ 2^-278` | `≈ 2^-230` |

The unique-decoding floor is `20 + t·[1 − log2(1 + D/n)]`. It covers only the proximity sampling term. The candidate fits the existing sampler without a compiler change; selecting it requires updating the decoder, archive, quota (`pq_proof_quota.rs:13-15,196-201,352`), transport and admission byte caps together at freeze. Its costs, which the reviewers MUST weigh:

- Sumcheck and weight construction are unchanged, so end-to-end proving improves by far less than 32×.
- The higher rate cuts the Johnson-regime margin: §6.2 gives `≈ 2^-70` at `Q = 2^80` under the same formula.
- Masking and correlated agreement must be re-derived at the new rate.
- Custody inputs barely fit: a payment with one `auth_kind = 1` input archives at `173,272 B`, with two at `178,533 B`, and a Shield with one at `178,561 B`. The candidate therefore permits at most one custody input per Internal/Exit payment and none in a Shield.

## 3. Versioned Spend Authorization, Unlinkability & Duplicate-Note Defense

### 3.1 Address commitment

```
A = SHAKE256(0x00 ‖ auth_kind ‖ auth_root ‖ nk, 48)
    1 B     1 B         48 B        48 B        → 98-byte preimage, one permutation
```

| `auth_kind` | `auth_root` | Authorization | Linkability |
|---|---|---|---|
| `0` (default) | `ask`, a 384-bit secret | In-circuit MAC only | Unlinkable |
| `1` (opt-in custody) | `pk_hash = SHAKE256(0x04 ‖ pk, 48)` | In-circuit tag plus external ML-DSA-65 `pk`, `sig` | Linkable by `pk`, as PFSH03 |

Tag bytes `0x00–0x04` keep their PFSH03 roles (`shake256.rs:26-30`); `0x05` is new. A payment address is `(A, ek)` with `ek` the ML-KEM-1024 encapsulation key. Under `auth_kind = 0` an address is static and safely reusable, because a spend reveals nothing key-linked. The circuit wires the public `k_i ∈ {0, 1}` into byte 1 of the address preimage and enforces `is_dummy_i · k_i = 0` (via existing linear/constant gating, adding zero rows; `circuit.rs:54-57,626-721`). Thus a note is spendable only under the kind its address committed to, and a dummy input cannot carry `k_i = 1`. For dummy inputs (`is_dummy_i = 1`, `v_in = 0`), wallets generate fresh random 384-bit dummy `ask_i` and `nk_i`, set `epoch_i` to the active writable epoch with a valid anchor (or empty root for an empty pool), and compute fresh unlinkable dummy `SN_i` and `auth_i`.

### 3.2 `auth_kind = 0`: slot-separated MAC

```
auth_i = SHAKE256(0x05 ‖ byte(i) ‖ ask_i ‖ ctx, 48)        i ∈ {0, 1}
         1 B     1 B       48 B    48 B                     → 98 bytes, one permutation per input
```

`auth_i` is a public input and a wire field. The circuit proves that `auth_i` was computed from the same `auth_root` that opens `A_i`. The slot byte precedes the key so that two inputs owned by one key yield different tags; without it equal tags would reveal common ownership and distinguish dummies.

Effects relative to PFSH03:

- Removes `pk_in0/1` and `sig_in0/1`: `2 × 1,952 + 2 × 3,309 = 10,522 B`.
- Net wire change `−10,522 + 96 (tags) + 48 (anchor_1) + 1,040 (proof growth) = −9,338 B` (≈ 9.4 KB) on both the structural payment and the archived Shield; `7,850 B` against the measured `149,582 B` payment.
- Eliminates spend-key linkage and the up-to-256-key recovery ring (`crates/privacy_binius_wallet/src/wallet.rs:193,392-407`) together with its change-cursor wrap (`wallet.rs:242-245`).
- Worst-case scanning drops from up to 256 trial decapsulations per output (with early exit on ring match) to one ML-KEM decapsulation per output per live scope.
- Removes two ML-DSA-65 verifications per payment from the validator path.

Costs, stated plainly: theft resistance now depends on zero knowledge as well as knowledge soundness, and `ask` must be present on the proving device. Both drive the activation prerequisites in §3.7.

### 3.3 `auth_kind = 1`: external ML-DSA-65 custody

For hardware wallets that sign but cannot prove. The circuit is identical; `auth_root = pk_hash` is not secret, so the tag alone authorizes nothing. For each slot with `k_i = 1` the validator MUST:

1. recompute `auth_i' = SHAKE256(0x05 ‖ byte(i) ‖ SHAKE256(0x04 ‖ pk_i, 48) ‖ ctx, 48)` and require `auth_i' = auth_i`, which binds `pk_i` to the spent note through the proof;
2. verify `sig_i` under `pk_i` over the 48-byte message `auth_i` with ML-DSA-65 context string `"PFSH04-SPEND"`.

Theft resistance for these notes reduces to ML-DSA-65 EUF-CMA plus extraction, as in PFSH03, with no zero-knowledge dependency. The host holds `nk` and `dk` and proves; the device holds only the signing key. Wire delta: `+5,261 B` per input (§2.3). Consensus verify-unit metering MUST be a deterministic function of canonical serialized fields (`crates/types/src/pq_proof_quota.rs:19-27,214-245`, `crates/types/src/pq_tree.rs:273-279`, `crates/execution/src/pq_proof_quota.rs:479-483`), never runtime execution or cache state: `verify_units = 240 + 5 · (k_0 + k_1 + [mode == Shield])` (`account_units` stay mode-based: `2` for Internal/Exit, `3` for Shield). The versioned PFSH04 `PqPair` record (extending `pq_payment.rs:341-355`, `crates/node/src/pq_pool_state.rs:88-94`, `pq_tree.rs:223-234`) MUST persist `(k_0, k_1)`, `(epoch_0, epoch_1)`, and `(anchor_0, anchor_1)` so admission, execution, cold reconstruction, checkpoint recovery and historical replay validate both ordered anchors and compute identical charges.

### 3.4 Position-bound nullifier

```
SN  = SHAKE256(0x02 ‖ nk ‖ LE64(pos) ‖ Coin, 48)           → 105-byte preimage, one permutation
LE64(pos) = LE24(leaf_index) ‖ LE32(epoch_i) ‖ 0x00         (56-bit representable range: 0 .. 2^56 - 1)
```

Reject leaf indices outside 24 bits and epochs outside 32 bits before packing bytes `49..57` of the serial preimage. The leaf bits also select the path in [Appendix B](#appendix-b-byte-conventions). Wallets compute the serial at scan time. Position distinguishes identical openings within a series. The serial index spans series (`pq_tree.rs:70-81,238-240`), so §4.3 derives a separate `nk` per asset. Keep global output-commitment uniqueness as a second check (`pq_tree.rs:242-251`, `private_action_admission.rs:282-287`, `formal/lean/PFSH02/ValueConservation.lean:74-79`).

### 3.5 Shield deposit authorization

Public Shield deposits keep an account-level ML-DSA-65 signature (`5,289 B` with account fields).

- **Hedged signing.** Three baseline signing paths exist: live L1 Shield signing (`crates/privacy_binius/src/lib.rs:145-182` via `crates/crypto_provider/src/lib.rs:87-103` `.try_sign(message, context)` over `Terms::signing_message` at `pq_payment.rs:111-122`), standalone `MintAuth::sign` (`mint_auth.rs:25-28`, digest `:116-123`), and standalone `SpendAuth::sign` (`mint_auth.rs:54-56`, digest `:94-106`). Every live ML-DSA-65 signer MUST supply fresh OS randomness for the FIPS-204 `rnd` input (`rnd != 0`); deterministic `rnd = 0^32` is reserved exclusively for golden-vector generation. Verifier vectors are unaffected.
- **First-debit key pinning.** Settlement MUST use `prepare_pq_account_debit_pinned` (`crates/execution/src/entrypoints.rs:3013-3024`) in place of the unpinned call at `crates/node/src/pq_payment_actions.rs:765` (`db159c4e1`). This removes the 160-bit unpinned-address window on a fresh account. It is a consensus rule change and activates only behind a height gate (Phase 1-C), because an ungated swap would break replay of historical Shields from unpinned accounts.

### 3.6 Canonical `ctx`

```
outer_fixed    = 72 B  ("PFPQ" ‖ version=2 ‖ profile ‖ mode ‖ asset[48] ‖ LE32(epoch_0) ‖ LE32(epoch_1) ‖ LE64(pub_fee) ‖ has_acct)
account_fields = account_id[20] ‖ LE64(sequence) ‖ pk[1952]   (1,980 B for Shield; empty otherwise)
outer_prefix   = outer_fixed ‖ account_fields                  (72 B Internal/Exit; 2,052 B Shield; mirrors pq_payment.rs:17-18,78-104)
POOL_ID_V2     = "PFT-PQ-SHIELDED-POOL-V2"                     (23 B ASCII; distinct from PFSH03 "PFT-PQ-SHIELDED-POOL-V1" at pq_payment.rs:23)

ctx_raw = SHAKE256("PFSH04-TXCTX" ‖ magic ‖ anchor_0 ‖ anchor_1 ‖ LE64(v_mint) ‖ LE64(v_unshield)
                   ‖ unshield_dest ‖ LE64(fee) ‖ SN_0 ‖ SN_1 ‖ C_out0 ‖ C_out1 ‖ env_0 ‖ env_1, 48)   (3,704 B preimage)
ctx     = SHAKE256("PFSH04-L1CTX" ‖ LE64(len(chain_id)) ‖ chain_id ‖ genesis_hash[48] ‖ LE32(protocol)
                   ‖ POOL_ID_V2 ‖ outer_prefix ‖ ctx_raw, 48)                                         (215 + len(chain_id) B, or 2,195 + len(chain_id) B for Shield)
```

Use the field encodings in [Appendix B](#appendix-b-byte-conventions). For `ctx_raw`, `magic` includes both kind bytes. Apply the public amount checks in §2.1 before accepting the statement.

`ctx` explicitly excludes `auth_0`, `auth_1`, any `pk_i`/`sig_i`, the 3,309-byte Shield signature and the proof bytes. Including them would be circular. Consequences:

- Proof bytes are malleable in principle without changing `ctx`. Duplicate and conflict detection MUST key on nullifiers, not on the body digest.
- Changing a bound field changes `ctx` and requires fresh tags. A replacement is owner-authorized separately. An older authorized replacement stays executable until consensus state spends its nullifiers.
- The Shield ML-DSA-65 signature uses context string `"PFSH04-SHIELD"` over `"PFSH04-MINT-AUTH" ‖ account_id[20] ‖ ctx_raw[48] ‖ LE32(48) ‖ ctx[48]` (mirroring `pq_payment.rs:111-122`).

### 3.7 Hard activation prerequisites for the MAC

`auth_kind = 0` MUST NOT activate until both hold.

**(a) Constant-time prover arithmetic.** Under a symmetric MAC a witness side channel is theft, not only a privacy loss. Required: `field.rs` free of secret-indexed tables and zero-branches on prover paths (today: `kmul16`/`kmul_portable` at `field.rs:183-211`, `kinv` at `:232-242`, limb skips at `:640-642`, table-terminated inversion at `:848-857`), and `binius_pcs.rs` free of witness-conditioned branches (today: `:1431-1442`, `:1481-1487`).

**(b) An externally reviewed adaptive multi-theorem reduction** with bound `κ + ε_cr + ε_zk + ε_prf` (knowledge error, collision resistance, zero knowledge, PRF security of keyed SHAKE256), covering all five obligations:

1. **Opening correspondence.** The extracted witness opens the honest note: collision resistance along `SN → Coin → A` forces the extracted `auth_root` to equal the honest `ask`, including for adversarially constructed notes and alternative openings.
2. **Adaptive proof simulation.** Multi-theorem zero knowledge under the oracle programming and auxiliary inputs used in the PRF hybrid.
3. **Joint key security.** `ask` appears in both the address and the tag; `nk` is derived independently.
4. **Per-account freshness.** Authorized contexts are tracked across repeated addresses and replacement payments.
5. **Canonical `ctx` binding** as defined in §3.6.

The reduction MUST extract on the real winning proof while the reduction still holds every honest key and runs the real prover, and only afterwards replace honest proofs with simulations. The forgery event (a fresh `ctx*` with a valid tag under the honest `ask`) refers to no proof and is checkable by a distinguisher who knows `ask`. Extraction therefore never runs against simulated proofs, and simulation-extractability (PFSH03's Appendix A.4) is not required.

## 4. Hash Boundary, Envelope KDF & Viewing Keys

### 4.1 Two-family hash boundary

| Role | PFSH03 | PFSH04 |
|---|---|---|
| Fiat–Shamir transcript, grinding, query sampling | SHA-512 counter mode | SHA-512 counter mode |
| Proof Merkle tree | SHA-512 counter mode, 384-bit truncation | unchanged |
| Addresses, coin commitments, nullifiers, pool tree nodes, `pk_hash` | SHAKE256 | SHAKE256 |
| MAC tags | — | SHAKE256 |
| `ctx_raw`, `ctx` | SHA-384 (`wire.rs:101-102`, `pq_payment.rs:94-95`) | SHAKE256 |
| Spend and mint signing digests | SHA-384 (`mint_auth.rs:94-106`, `:116-123`) | SHAKE256 |
| Envelope KDF | HMAC-SHA-384 ×2 (`payment.rs:123-139`) | KMAC256 |
| Wallet key hierarchy | Hand-rolled HMAC-SHA-384 expand (`crates/privacy_binius_wallet/src/keys.rs:34-62`) | KMAC256 |
| Address framing, admission & review digests, `PqFrame` metadata digest | SHA-384 (`pq_address.rs:40-43,57-58`, `private_action_admission.rs:277-280`, `wallet.rs:471-483`, `pq_proof_quota.rs:845-857,910-923`) | SHAKE256 |

Only the Binius compiler uses SHA-512. PFSH04 removes SHA-384. Existing L1 payer IDs keep FIPS-202 SHA3-384. Keep the PFSH03 hash rules for decoding and replay. [Appendix B](#appendix-b-byte-conventions) specifies the address, envelope and digest bytes.

### 4.2 Envelope encryption

ML-KEM-1024 and AES-256-GCM are retained; the envelope stays `1,568 + 102 = 1,670 B` (`wire.rs:27-30`). The two HMAC calls are replaced by one combiner:

```
K ‖ N = KMAC256(key = ss, X = "PFSH04-ENV" ‖ SHAKE256(ek, 48) ‖ ct ‖ Coin, L = 352 bits, S = "")
K = first 32 B (AES-256-GCM key),  N = next 12 B (nonce),  AAD = Coin
```

`ss` is the 32-byte ML-KEM shared secret, `ek` the recipient encapsulation key, `ct` the 1,568-byte KEM ciphertext. Binding `SHAKE256(ek, 48)` ties the key to the intended recipient. The construction MUST be reviewed against SP 800-227 and frozen with ACVP test vectors for KMAC256 and ML-KEM-1024 before activation. ML-KEM-1024 is kept over ML-KEM-768 because confidentiality is the one property with unbounded harvest-now-decrypt-later exposure and the saving is under 1% of the wire.

**Disclosure: no incoming-note forward secrecy.** Receiving is non-interactive and `dk` is long-lived. Anyone who later obtains `dk` can decrypt every past note sent to that address. Documentation MUST NOT claim forward secrecy.

### 4.3 Key hierarchy and viewing keys

Each `(account, asset_id, scope)` derives four secrets through independent hardened KMAC256 branches. No branch is derivable from another. Use the asset selector in Appendix B and the `network_frame` of `pq_address.rs:25-35`.

```
network_frame = BE32(len(chain_id)) ‖ chain_id ‖ BE32(48) ‖ genesis_hash[48]
branch(label, L) = KMAC256(key = seed,
                           X = network_frame
                               ‖ asset_id[48] ‖ LE32(account) ‖ LE32(scope),
                           L, S = "PFSH04-KEY/" ‖ label)
ask     = branch("ask", 384 bits)                nk  = branch("nk", 384 bits)
dk_seed = branch("dk", 512 bits)                 ovk = branch("ovk", 256 bits)
dk      = ML-KEM-1024.KeyGen(d = dk_seed[0..32], z = dk_seed[32..64])   (matches payment.rs:65-66)
```

| Key | Contents | Capability |
|---|---|---|
| Incoming viewing key `ivk` | `dk` | Decrypt incoming notes |
| Full viewing key `fvk` | `(A, dk, nk)` | Incoming notes plus spend detection (computes `SN`) |
| Outgoing viewing key `ovk` | independent branch | Decrypt the account's outbound receipts |
| Spend key | `ask` (or the device key for `auth_kind = 1`) | Authorize spends |

- **Zero spend authority** is derivable from `ivk`, `fvk` or `ovk`. Exporting a viewing key never exports the seed.
- **Outbound receipts (v1).** For each payment the wallet generates a fresh 96-bit OS-random `salt[12]`, derives a one-time 256-bit key `K_rec = KMAC256(key = ovk, X = "PFSH04-OREC-KEY" ‖ ctx[48] ‖ salt[12], L = 256 bits, S = "")`, and encrypts the `316 B` plaintext `A_0[48] ‖ LE64(v_0)[8] ‖ R_0[78] ‖ A_1[48] ‖ LE64(v_1)[8] ‖ R_1[78] ‖ ctx[48]` (`2 × 134 + 48 B`, matching `BLIND_SECRET_BYTES = 78` at `shake256.rs:22` and `wire.rs:28`) with AES-256-GCM under `(K_rec, N = 0^12, AAD = "PFSH04-OREC-V1" ‖ ctx)`. Because each `(ctx, salt)` derives a fresh 256-bit key used with `N = 0^12` at most once, nonce uniqueness satisfies NIST SP 800-38D §8 even across concurrent wallet instances and restore. Stored record: `salt[12] ‖ ct[316] ‖ tag[16] = 344 B` (`≈ 0.35 KB`). Receipts are wallet/gateway data, not consensus bytes, and do not change §2.3.
- **Scoping.** Series scope is built into `asset_id` in `branch(label, L)`. Time scope is achieved by rotating `scope`, yielding a fresh `(A, ek)`. Live scopes per `(account, asset_id)` are bounded (wallet default 8), since scan cost is one decapsulation per output per live scope. Unlinkable identities are separate accounts.
- Out of scope by decision: oblivious message retrieval, fuzzy tags and view tags.

## 5. Pool, Anchors, Lifecycle & Blast-Radius Controls

### 5.1 Per-asset depth-24 trees with per-input anchors

- One depth-24 SHAKE256 tree per asset series, with epochs of `2^24` leaves and a 256-anchor window (`crates/types/src/pq_tree.rs:11-13`). The asset selector stays public.
- **Independent anchors.** Validators MUST check each retained root under [Appendix B](#appendix-b-byte-conventions). The versioned `PqPair` MUST store `(epoch_0, anchor_0)` and `(epoch_1, anchor_1)` (§3.3). The inputs may come from different epochs. Each reveals its epoch, with up to `2^24` leaves.
- **Position counters.** Pool state and wallets use `u64` for the 56-bit position (§3.4). Before packing `pos`, implementations MUST check the `u64` to `u32` conversion of `PqAsset.epoch` and reject epochs ≥ `2^32` without truncation. Upgrade the format before epoch `2^32` becomes writable.
- **Versioned extension.** Tag each pool head with its version. Dispatch payments under §2.3.

### 5.2 Lifecycle state machine

Before any action at each height, including empty blocks, consensus MUST apply scheduled events, expiry, §5.6 snapshots and all resulting transitions through closure. Execute actions in canonical order. Recompute transitions after each action. Before each settlement recheck stops, permissions, fees and `wind_down`, even on cache or pin hits.

| PFSH04 state | Shield | Internal | Exit | Collector withdrawal | Issued Exit fee |
|---|---|---|---|---|---|
| `ACTIVE` | yes | yes | yes | yes | scheduled |
| `ACTIVE` + HEALTH | no | yes | yes | yes | scheduled |
| `ACTIVE` + PAUSE | no | no | yes | yes | scheduled |
| `EXIT_ONLY` or `DRAINING` | no | no | yes | yes | `0` |
| `CLOSED` | no | no | no | no | — |

| Effect | Trigger |
|---|---|
| HEALTH | Family NAV halted, unresolved family reserve challenge, paused or impaired bucket, or inactive governing route. |
| PAUSE | Effective PQ pool pause (`pq_payment_rehearsal_v1` with `value = 0`). `orchard_pool_paused` excludes isolated PQ batches. |
| `ACTIVE → EXIT_ONLY` | Ratified `pq_series_wind_down_v2:<asset_id>`, governance reserve-failure ruling naming this series, retired bucket, active disclosure rule for this exact series, or governing route expiry without a successor. |
| `EXIT_ONLY → DRAINING` | Ratified governance order to drain. |
| `DRAINING → CLOSED` | Automatic when aggregate reserve and collected fees both reach zero. |

Consensus MUST persist all lifecycle transitions. None can reverse. Derive HEALTH and PAUSE from the ledger without storage or timeout. Final transitions override PAUSE, which overrides HEALTH. Remove each stop automatically when its causes clear. Internal can combine notes without minting.

A family reserve challenge is unresolved while its packet has `state = challenged` and `epoch > finalized_epoch` unless governance dismisses that packet by its identifier. Finalizing a same-epoch replacement or a later epoch clears it. Neither dismissal nor clearing lifts a NAV halt, which is a separate cause of HEALTH. A challenge alone never ends a series.

Each series has one governing route, initially its own. A ratified record naming the series and a live successor that assumes its liabilities transfers all route checks to that successor. A newer family epoch alone changes nothing. Expiry (`height >= expires_at_height`) precedes same-block actions. A later handover cannot reverse it.

For closure and route retirement, sum each series’ reserves and collected fees separately across PFSH03 and PFSH04. Consensus MUST reject scheduling the retirement of a governing route unless the series is `CLOSED` or a successor has already assumed both sums. Governance ends an open series by winding it down first.

Consensus MUST verify PFSH04 with `wind_down = 0` throughout `ACTIVE`. In `EXIT_ONLY` and `DRAINING`, require `1` and self-change (§2.1).

### 5.3 PFSH04 Exit liveness and impaired-bucket accounting

PFSH04 Exit MUST pass §5.2, fee, disclosure and settlement checks.

1. structural validity (issue and family identity, immutable series ID, bucket record well-formed);
2. `reserve >= outflow`, with `outflow = X + F`, in checked arithmetic;
3. before-and-after backing conservation (`pq_payment_actions.rs:624-635`): `next_held = C + F`, `before = R + C`, `after = R' + next_held`, `required_backing = max(before, after) = R + C`, requiring `outstanding >= required_backing` in checked arithmetic;
4. recipient eligibility and trustline authorization and capacity;
5. the freeze (§5.5) and outflow limiter (§5.6).

Exit MUST NOT require a live route, running NAV or active bucket. Credit only the original series.

With shielded reserve `R`, collector custody `C`, exit amount `X`, fee `F` and recipient trustline balance `L`:

```
Exit:                 R' = R − X − F,   C' = C + F,   L' = L + X   (R' + C' + L' = R + C + L; required_backing = R + C)
Collector withdrawal: R' = R,           C' = C − W,   L' = L + W   (R' + C' + L' = R + C + L; required_backing = R + C)
```

Outstanding liabilities and backing assets are unchanged. Holders share impairment pari passu under the original series’ redemption rules. Exit gives no treasury guarantee.

**Disclosure.** For PFSH04 only an active rule for this exact series triggers `pq_unsupported_disclosure`. Consensus MUST exempt Exits proving `wind_down = 1`. PFSH03 MUST check series, family and registry.

### 5.4 Wind-down and dust

- **Collector withdrawal.** Allow `pq_private_fee_withdraw_v1` until `CLOSED`. Bypass `enabled_issue` deposit health and disclosure checks. Enforce §5.3 backing.
- **Dust.** Issued Internal fees MUST be positive. Issued Exit fees MUST be zero for PFSH04 with `wind_down = 1` and positive otherwise. At PFSH04 activation, governance, pricing, candidate checks, settlement, RPC quotes, native wallet, CLI and browser MUST apply the exception together, including `pq_minimum_v1` in `check_pq_fee_at_height`. Native fees, quotas and admission limits remain unchanged.

### 5.5 Reformed emergency exit-freeze

At PFSH04 activation, `pq_series_exit_freeze_v2` MUST replace `PQ_EXIT_FREEZE_UNTIL_V1` for both pool versions of each series. Use the old rule for earlier heights.

| Rule | PFSH03 (`shielded_bridge_governance.rs:173-181,2359-2378`; `consensus_artifacts.rs:4497-4511`; `execution_actions.rs:2294-2313`) | PFSH04 (`pq_series_exit_freeze_v2(asset_id)`) |
|---|---|---|
| Scope & quorum | Chain-wide; `min(n, floor(5n/6) + 1)` (6 of 6) | Per-series (`asset_id`); `ceil(5n/6)` (5 of 6) |
| Initial interval | `height <= value`; ≤ `604,800` blocks per amendment | Half-open `[freeze_start, initial_end)` from amendment activation height; `initial_end − freeze_start ≤ 604,800` |
| Renewal | Unlimited; only the latest amendment is read | At most `1`, on a fresh `ceil(5n/6)` vote while active, extending by ≤ `604,800` (`final_end − freeze_start ≤ 1,209,600`) |
| Cooldown | None | Mandatory `[final_end, cooldown_end)` with `cooldown_end − final_end = final_end − freeze_start` |

The two quorum formulas differ only when 6 divides `n` (`n = 25 → 21`, `n = 35 → 30` under both); at `n = 6` the old rule lets one offline validator veto the brake during a live exploit. Consensus persists per-series freeze history `(freeze_start, final_end, renewal_used, cooldown_end)` and enforces identical validation at proposal admission and settlement. During `[final_end, cooldown_end)` any new freeze amendment for that series MUST be rejected, and exits stay open under the outflow limiter. An early lift at `lift_height` sets `final_end = lift_height` and `cooldown_end = lift_height + (lift_height − freeze_start)`.

### 5.6 Automatic exit-outflow limiter and launch ceiling

Both versions share one counter per series. For an Exit from version `v`, let `F` be the actual fee. For issued Exits, `F_min` is the lowest fee that passes both the issued schedule and any active `fee_schedule_v1` minimum at the candidate height. For PFT, use the minimum Exit fee for an existing destination at that height. Compute `pq_minimum_v1` from the raw serialized payment length in bytes, excluding archive framing. Exclude optional overpayment and account creation charges from `F_min`. Reject if no fee is admissible.

```
w                 = floor(height / 14,400)
R_w               = R_03_w + R_04_w
effective_floor_w = max(floor_w, 1) if R_w > 0 in EXIT_ONLY/DRAINING, else floor_w
cap_w             = max(floor(R_w × 5 / 100), effective_floor_w)
limit             = cap_w
if F_min > 0:
    limit         = max(cap_w, min(R_v_w, 2 × F_min + 1))
pass outflow check iff consumed_w + X + F ≤ limit
```

- Consensus MUST authenticate `(w, R_03_w, R_04_w, floor_w, consumed_w)`. At the first block of every window, even an empty block, snapshot each version’s reserve `R_v_w` and the governance floor from its parent. At mid-window activation use the activation block’s parent. At genesis or series creation start with zero reserves and the configured initial floor (default zero).
- Start consumption at zero. Add `X + F` for every admitted Exit in execution order. Use checked `u128` for cap and limit calculations and checked `u64` for consumption. Reject overflow. Exclude collector withdrawals. Only a new window resets consumption or applies floor changes. Stops and resumptions preserve consumption, snapshots and freeze history.
- A zero-fee Exit always uses `cap_w`. Extra room for a fee applies only to that Exit. Assume an eligible existing recipient, a fixed fee at the minimum `f` and a fresh window. A wallet can spend a note of value `V > f` in full if `V ≤ 2f + 1`. Otherwise it can debit `f + 1` and retain more than `f`. Repeat in later windows (§5.2).
- With no inflows and only the 5% term binding, two aligned windows allow at most 9.75% outflow. An unaligned 28,800-block interval can touch three windows and allow up to 14.2625%. These percentages exclude floor and fee allowances.
- **Launch ceiling.** Shield MUST be rejected when `R + v_mint` would exceed the per-asset governance reserve ceiling.

Per-asset reserve accounting already bounds counterfeit exits by the reserve. The limiter bounds outflow each window without a vote. A freeze can halt further Exits.

## 6. Honest Soundness & Formal Verification Posture

### 6.1 Retired from ship gates

| Retired item | Why |
|---|---|
| `Peel(M)` as a bespoke lemma | A custom greedy-peeling list bound with no published fallback (`docs/specs/pq-private-payments-integration.md:281`). Replaced by the textbook Johnson bound plus BCIKS20 correlated agreement. If the constants do not close, `t` rises; no new lemma is invented. |
| Theorem 2A as a single-team ship gate | Both value conservation and spend authorization rested on one unreviewed compressed-oracle argument. It remains non-normative research. |
| Appendix A.4 | Simulation-extractability is not needed (§3.7). |
| `pfsh03_theorem4_zero_appA4` | Takes `hBound` and returns `hBound` (`formal/lean/PFSH02/AuthAndPrivacy.lean:224-234`). |
| `three_block_sha512_qro_reduction` prose | Proved by `rfl` and `List.length_map` (`formal/lean/PFSH02/CompressedOracle.lean:338-344`); it contains no adversary, no quantum query and no SHA-512. |
| Claims built on `theorem2A_telescoped_bound` | The per-query inequality `hstep` is assumed (`CompressedOracle.lean:279-288`); it is the entire argument. |

"0 sorrys, 0 custom axioms" is true of these files and is not a soundness claim. Headers that still say PFSH02 (`crates/privacy_binius/src/lib.rs:1`, `crates/node/src/pq_pool_state.rs:1`) and the statement that a payment "carries no public … key … or signature" (`docs/quantum/private-payments.md:33`) are corrected in Phase 1-A.

### 6.2 Normative soundness basis

1. **Classical ROM.** Round-by-round knowledge soundness of the interactive oracle proof in the Johnson regime, assembled from BCIKS20 correlated agreement and the Johnson list bound, compiled by BCS. No published theorem covers this Ligero-shaped test with its masks, so the proof MUST be written and externally reviewed. Target: at least 128 bits classical.
2. **Independent clean-room verifier**, built from this specification by a team that has not read the reference implementation, agreeing on all shared vectors and on adversarial rejects.
3. **Quantum security is conjectural**, under the CMS19 compiler bound `O(Q²·ε_rbr + Q³/2^λ)` with `λ = 384`. The claimed row credits no grinding.

Baseline (`n = 2^21`, `t = 52`, `ρ ≈ 2^-11.86`, `sqrt(ρ) ≈ 0.0164`):

| Regime | Per-attempt error | `Q = 2^80` | `Q = 2^96` | Status |
|---|---|---|---|---|
| Unique decoding (≈ 1 bit/query) | `2^-52` (`2^-72` with grinding) | vacuous | vacuous | Classical catastrophe floor only |
| **Johnson, agreement `1.5·sqrt(ρ)` (5.34 bits/query), no grinding** | `≈ 2^-278` | **`≈ 2^-118`** | **`≈ 2^-86`** | **The claim (conjectural)** |
| Johnson with grinding credited | `≈ 2^-298` | `≈ 2^-138` | `≈ 2^-96` (`Q³/2^384` term) | Not claimed |

Supporting terms are negligible: using the `m' = 3` BCIKS20 instantiation documented at `docs/security/peel-binius-shielded-pq-payments.md:1308-1322` with PFSH04 batching degree `l = 169` (`binius_pcs.rs:1792-1804`), `ε_curve = 169 × 3.5^7 × n² / (3 × ρ^(3/2) × 2^384) ≈ 2^-305.75`; the largest algebraic degree term over PFSH04's `2,270,864` scalar constraints (max `alpha` degree `2,270,863`, §2.1) is `2,270,863 / 2^384 ≈ 2^-362.89`, or `≈ 2^-351.03` after multiplying by the Johnson list bound `1/ρ ≈ 2^11.86`. The bound is vacuous near `Q ≈ 2^128`. For the §2.5 candidate the same formula gives `2.81` bits/query, `≈ 2^-230` per attempt, hence `≈ 2^-70` at `Q = 2^80` and `≈ 2^-38` at `Q = 2^96`: a stronger classical floor bought with a weaker conjectural quantum margin.

The five conjectural gaps, all of which MUST appear wherever a quantum figure is quoted:

1. **RBR knowledge soundness in the Johnson regime** for this protocol, pending the written, reviewed proof.
2. **Quantum indifferentiability of the 3×SHA-512 truncation construction** from a random oracle; assumed.
3. **Grinding in the QROM**; no theorem exists, so it is not credited.
4. **CMS19 constants** hidden in the `O(·)`.
5. **Zero knowledge of the masking under adaptive QROM reprogramming.**

No document may state a single "N-bit quantum security" headline for PFSH04.

### 6.3 Lean 4 scope

The proposed PFSH04 release requires the following three Lean gates. The [current proofs](#round-34-sampling-and-masked-reedsolomon-distance) cover the PFSH03 baseline only.

- **Parameter arithmetic**: row counts, packing, `M_K`, degree bound, sampler capacity, query and rate arithmetic (`formal/lean/PFSH02/Params.lean`, extended for PFSH04).
- **Wire serialization bounds**: `P(t, c, s)`, `s_max`, and every sum in §2.3 against the archive cap.
- **Pool supply and reserve conservation by induction** over Shield, Internal, Exit and collector withdrawal, including `R' + C' + L' = R + C + L`, limiter monotonicity and the lifecycle invariants (`formal/lean/PFSH02/ValueConservation.lean`, extended).

Lean artifacts MUST NOT be described as establishing QROM soundness, extraction, or zero knowledge. Every theorem docstring states its hypotheses in full.

## 7. Proving Posture, Transport & Phased Rollout

### 7.1 Proving posture

- **Official path: the native wallet daemon** `pftl-pq-walletd` (`crates/node/src/bin/pftl_pq_walletd.rs`, bridge at `python/postfiat_rpc/pq_browser.py:395-412`). The browser wallet already hands proving to it (`wallet-web/src/components/PqPayments.jsx:112`).
- **Standalone browser WASM32 proving is withheld** until a constant-time, multi-worker build meets mobile memory and latency budgets on Android Chrome and iOS WebView.
- **Delegated proving with exported spending secrets is prohibited.** `ask` never leaves the proving device. A user who cannot prove locally uses `auth_kind = 1` custody or a trusted native host.

Constant-time WASM32 model (*projected*, throughputs unmeasured). PFSH03 proving took `24.6184 s` (1 core) and `2.7111 s` (16 threads). See §1.1, `tools/pft-binius-shielded-pq/rust_1core_bench.json` and `tools/pft-binius-shielded-pq/bench_results.json`, and PFSH02 figures in `docs/quantum/private-payments.md:53-59`.

| Item | Value |
|---|---|
| Commitment base-field multiplication equivalents | `2,048 × (168 + 24) × 5,120 = 2,013,265,920` (`2.013B`) |
| Sumcheck, weights, reconstruction (dense 54-mul ops at `field.rs:541-542`) | sumcheck/folds `≈ 1.20B` (`22.28M × 54`) + weights `≈ 0.23B` (`4.27M × 54`) + reconstruction/evals `≈ 0.06–0.24B` → **`≈ 3.50–3.68B` total** |
| SHA-512 compressions (tree + max subtree reconstruction + expected grinding) | `16,777,215` + `425,932` (`52 × 8,191`) + `2,097,152` (`2 × 2^20`) = `19,300,299` (`≈ 19.30M`) |
| Single-core estimate at 50M mul-eq/s, 2M compressions/s, 6 s residual (using `3.504B`) | `3.504B/50M + 19.30M/2M + 6 ≈ 85.7 s` (`≈ 89.2 s` at `3.68B`) |
| Sensitivity at 25–100M mul-eq/s | `51–156 s` |

Even ideal four-worker scaling misses the 10 s target.

**Prover memory.** The first two-pass PFSH04 circuit prover measured `215.7 MiB` peak process RSS across 20 runs on a 128-core server (16 threads, Rust 1.95 release build). Browser qualification remains open. Report peak RSS and setup separately from warm medians over at least 20 trials with two inputs and two outputs, at 1 and 16 threads. Record load, proof and payment bytes, proving with encoding and verification with decoding. Count grinding separately from sampling error.

### 7.2 Transport and DoS posture

`pq_batch_v2` is cut from PFSH04 (Appendix A, clash 5). One proof per payment; no aggregator dependency.

At the baseline `PqFrame` (`crates/types/src/pq_proof_quota.rs:809-817`) and its split/restore codec (`crates/node/src/pq_transport.rs:161-223`) have no live transport caller; digest-first propagation does not exist on `main`. Before any governance raise of the proof quota above the launch value `P = 4` (`PQ_QUOTA_LAUNCH_PROOFS`, `pq_proof_quota.rs:11`), all of the following MUST be wired and live:

1. `PqFrame` digest-first binary transport for proposals, votes, certified delivery and catch-up;
2. authenticated digest announcements;
3. bounded missing-body retrieval;
4. full body availability before a validator votes;
5. per-peer invalid-body rate limits;
6. a 1,024-entry FIFO negative cache for definite `InvalidProof` and `Encoding` only. Both verdict caches and scoped batch pins (`PqPins`) MUST key on `(chain_id, genesis, protocol, payment_digest)` and include the derived `wind_down` for PFSH04. Never cache `Aborted`, `AdmissionTimeout`, `LocalUnavailable` or ordered-state failures.

Attack surface at the hard ceiling of 16 proofs per block (`PQ_QUOTA_MAX_PROOFS`, `PQ_QUOTA_MAX_BYTES = 2,560,000`; `pq_proof_quota.rs:12-15`), six validators:

| Cold workload | Per validator | Six-validator cluster |
|---|---:|---:|
| 16 late rejects × 15 ms | `240 ms` CPU | `1.44 CPU-s` |
| 16 full verifications × 25 ms | `400 ms` CPU | `2.40 CPU-s` |
| Maximum charged bodies | `2.56 MB` | `15.36 MB` |

A rejected body pays no fee, and one grind (about `2^20` SHA-512 calls) can be replayed indefinitely without a negative cache. There is therefore no protocol-enforced ceiling on validator cost per attacker dollar; the per-peer budget plus the negative cache are the controls. Consensus-class verifier pools stay separate from admission pools (`crates/node/src/pq_payment_actions.rs:32-87,189-245`).

### 7.3 Phased rollout

**Phase 1-A and 1-B at `db159c4e1`**. These changes already exist on the
PFSH03 path. Their presence does not establish PFSH04 activation or historical
byte-for-byte replay across every client.

| Change | Code and check |
| --- | --- |
| Typed abort and completed verdict cache | `crates/privacy_binius/src/lib.rs` · `classify_pcs_error` and `crates/node/src/pq_payment_actions.rs` · `finish`. A completed success is cached before the deadline check. Aborts bypass the negative cache. |
| Mode-specific fees | `crates/execution/src/pq_proof_quota.rs` · `effective_pq_fee_requirements_v1`, `scaled_fees_and_epoch_bounds`. Exit has its own multiplier ceiling. |
| Prover memory | `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs` · `prove` drops `wb_full` and `wc_full` after their respective folds. |
| Change-key exhaustion | `crates/privacy_binius_wallet/src/wallet.rs` · `exhaustion_stays_sticky_across_explicit_reuse`, `restore_skips_spent_keys_and_commits_cursor_only_after_validation`. Consent to reuse is scoped to the order. |
| Signing and portable arithmetic | See the [implementation boundary](#implementation-boundary). End-to-end timing review remains open. |
| Pool checkpoints | `crates/storage/src/pq_pool.rs` · `PQ_POOL_CHECKPOINT_INTERVAL` is 4,096 pairs. `rebuild` can fall back to history. A checkpoint interval is no unconditional bound on restart work. |

**SPEC ONLY / NOT YET IMPLEMENTED**

**Phase 1-C — height-gated governance wave (default off; replay byte-identical below the gate).**

- [ ] `prepare_pq_account_debit_pinned` enforcement (§3.5).
- [ ] Lifecycle, temporary stops and collector withdrawal (§§5.2–5.4), with archived-chain replay.
- [ ] Live `PqFrame` transport wiring (§7.2).

**PFSH03.** Before PFSH04 activation, Shield and Internal MUST pass both §5.2 and their existing structural, backing and disclosure checks (series, family and registry). From activation consensus MUST reject both permanently and apply §§5.5–5.6 to both versions. Until `CLOSED`, Exit retains PFSH03 proof, anchor, fee, disclosure and `enabled_issue` eligibility checks.

A positive PFSH03 note at or below the fee cannot exit alone. Wallets MUST combine where possible before permanent deposit closure, using at most two same-epoch inputs. Stranded value stays backed in reserve and prevents closure. It blocks route retirement unless a successor assumes it (§5.2). Claim a full PFSH03 drain only at zero reserve.

**Phase 2 — PFSH04 activation.** Activate the new pool, format, proof, keys and controls (§§2–5) only after §7.4. Keep PFSH03 decoding and redemption. Warn that a public Exit followed by a new Shield can link the two payments. The milestone is complete only when the functionality works through the Python CLI and then the user-facing wallet.

### 7.4 Non-waivable activation gates

PFSH04 MUST NOT activate on any value-bearing network until every item holds. No governance vote may waive an item.

- [ ] Written, externally reviewed BCIKS20 + Johnson round-by-round soundness proof for the exact protocol and frozen parameters.
- [ ] Complete, externally reviewed adaptive MAC ZK/PRF reduction covering the five obligations of §3.7.
- [ ] Independent clean-room verifier in agreement on all shared PFSH04 transcript vectors (§2.2) and adversarial rejects.
- [ ] Constant-time prover qualification: differential equivalence across accelerated and portable builds, plus timing qualification of generated native and WASM code.
- [ ] ACVP vectors for KMAC256 (envelope KDF and key hierarchy) and ML-KEM-1024, frozen.
- [ ] Frozen genesis hash comparison and exact replay equivalence of affected historical chains.
- [ ] Parameter freeze confirmation: exactly one of `n = 2^21, t = 52` (`160,000 B` cap) or `H = 512, n = 2^16, t = 82` (`176,000 B` cap) is selected on the external reviewers' written assessment and frozen into genesis. Absent a written recommendation for the candidate, the baseline ships.

## Appendix A: Dialectic Decision Record (Fable 5.2 × Astra 6.3, PM-Adjudicated)

Two rounds of position papers and cross-examination, followed by PM Adjudication #2, which is final and supersedes any earlier position.

| # | Clash | Locked outcome | Rejected alternative and deciding numbers |
|---|---|---|---|
| 1 | Spend authorization | In-circuit slot-separated MAC (`auth_kind = 0`) with a versioned custody kind (`auth_kind = 1`) | **In-circuit ML-DSA-65**: `≥ 174` permutations per verification, `≥ 348` for two, `2,672,640` χ rows; `≥ 3,119,654` total rows forces a `2^22` domain; dense weights alone `1,920 MiB`; about `200 s` native. |
| 2 | Proof system and state hash | Evolved Binius over SHAKE256; re-based soundness claim; WHIR/FRI as non-blocking research | **Poseidon2 for consensus state**: holding 384-bit digests and `2^128` quantum collision resistance over a 31-bit field needs 13-element capacity, i.e. a width-40 sponge or three width-24 permutations per node, with no audited instance. Audited instances give about 124-bit classical and 82-bit BHT-quantum collision resistance. Algebraic cryptanalysis risk is unacceptable for permanent state. |
| 3 | Tree topology | Per-asset depth-24, independent per-input anchors, 56-bit `u64` positions | **Unified depth-32 tree**: `+16` permutations; `590,531` active rows (including 16 extra private direction bits) forces a `2^20` domain; about `2×` prover time and RAM; `2^32 = 4,294,967,296` leaves (`2,147,483,648` two-output pair pages) cold walk; no anonymity gain while the asset selector is public. |
| 4 | Asset privacy | Public asset selector, per-asset reserves | **Hidden-asset MASP**: incompatible with per-asset trustline backing, per-asset reserve and fee invariants, and impaired-bucket pari-passu accounting; it would also require a hidden-fee design. |
| 5 | Aggregation and transport | `pq_batch_v2` cut; `PqFrame` digest-first transport gates any quota raise | **`pq_batch_v2`**: left unquantified (`pq-private-payments-integration.md:708-710`); the dialectic audit concluded shipping full original bodies without a proven quota discount adds complexity with zero throughput gain. |
| 6 | Freeze and blast radius | `ceil(5n/6)` quorum, `604,800`-block cap, one renewal, equal cooldown, automatic limiter | **Unlimited renewable freezes**: indefinite confiscation risk. **6-of-6 unanimity**: a single offline validator vetoes the emergency brake. |

**Concessions by Claude Fable 5.2.**

- The Round 1 "≥ 100-bit published-only floor at `t ≈ 80`" does not fit: `t = 80` gives a `180,108 B` proof and needs a sampler change; even `t = 64` (`160,164 B` payment) exceeds the payment allocation. The unique-decoding tier is a classical catastrophe floor, vacuous in the quantum setting at any shippable `t`.
- "False statement implies soundness break" was too loose for the MAC; hash statements are existentially trivial, so extraction and an ordered hybrid are required (§3.7).
- The MAC turns a zero-knowledge failure into theft and excludes signing-only hardware wallets, hence the constant-time gate and `auth_kind = 1`.
- One freeze renewal; Astra's lifecycle states as the governance-visible layer; the need for outbound receipts and time scoping; the O(history) cold-restart problem and local checkpoints.
- The historical PFSH03 estimate is in §1.1. An ungated switch to the pinned debit helper changes consensus (`Ordering::Acquire` was retained as a Phase 1-A requirement per PM Adjudication #2).

**Concessions by GPT Astra 6.3.**

- Hidden in-circuit ML-DSA-65 is infeasible in this arithmetization (clash 1 numbers are Astra's own).
- Binius evolution is the primary ship candidate; the proof-compiler replacement and the `≤ 81,920 B` proof target are withdrawn; Poseidon2 is withdrawn as a PFSH04 dependency.
- Per-asset depth-24 with two independently validated anchors over a unified depth-32 tree.
- Renewable freezes are replaced by the bounded rule; a fee subsidy for dust is replaced by a zero wind-down fee.
- `pq_batch_v2` is cut; standalone browser proving is withheld rather than targeted at `< 10 s`.

**Corrections that carried into the lock.** Astra's exact arithmetic replaced Fable's estimates: `462,528` rows (not `≈ 462,374`), 81 queries (not 80) for a 100-bit unique-decoding floor at `n = 2^21`, and the 72-query sampler limit. Astra's slot-separation requirement and five-obligation list define the MAC gate. The PM fixed the tag byte order (`byte(i)` before `ask_i`), set the limiter at 5% per `14,400` blocks (Fable proposed 10% per window; Astra 1% of the reserve ceiling per `86,400` blocks), kept `n = 2^21, t = 52` as the baseline, and recorded Astra's `n = 2^16, t = 82` set as the single pre-freeze evaluation option.

## Appendix B. Byte conventions

Offsets start at zero in the named object. Ranges exclude the end. Reject noncanonical fields and trailing bytes. `X(m) = SHAKE256(m, 48)`. Proof offsets and rounds use the §2.4 baseline.

| Field and bytes | Encoding or check |
|---|---|
| Outer 5 | Profile 2 for issued Internal and issued Exit. Profile 1 otherwise. |
| Outer 6 | Internal 0, Shield 1, Exit 2. |
| Outer 7..55 | PFT uses 48 zero bytes. An issued asset uses the exact source-series ID. |
| Outer 63..71 and inner 152..160 | Issued Shield requires a positive public fee and zero inner fee. Otherwise the public fee is zero. The PFT inner fee MUST meet the minimum. Issued Internal and Exit require an exact accepted fee, including zero under §5.4. |
| Outer 71 | Payer flag 1 for Shield and 0 otherwise. The inner body starts at 72 without a payer. |
| Shield 72..92 | Use the first 20 bytes of `SHA3-384("postfiat.address.v1" ‖ 0x00 ‖ pk)`, the existing L1 payer ID. Omit the text prefix `pf`. Reject the all-zero ID. |
| Shield 92..100, 100..2052, 2052..5361 | Positive LE64 sequence, payer key, signature. The §3.6 prefix ends just before the signature at 2052. The inner body starts at 5361. |
| Inner 104..112, 112..120 | Mint and exit must pass §2.1. |
| Inner 120..152 | Exit uses twelve zero bytes then the nonzero raw 20-byte L1 recipient ID. Other modes use 32 zero bytes. |
| Inner `(3788 + 5261(k_0 + k_1))..(3792 + 5261(k_0 + k_1))` | The LE32 length counts all remaining proof bytes. Baseline framing requires 9 through 137,868 bytes, including the eight-byte selector and at least one payload byte. Parsers MUST then read and verify the complete proof. |
| Statement 106 | Encode `wind_down` as 0 for false or 1 for true. No payment byte carries it. |
| Chain ID | Count exact UTF-8 bytes without normalization or terminator. Use LE64 for the length in §3.6 and BE32 in §4.3. The network frame requires 1 through 255 chain ID bytes. |
| Coin preimage 0..135 | For inputs and outputs, `Coin = X(0x01 ‖ A[48] ‖ LE64(value) ‖ blinding[78])`. |
| Pool leaf and parent | The empty leaf is 48 zero bytes. A parent is `X(0x03 ‖ left[48] ‖ right[48])`. Hash two copies of each empty node for 24 levels to get the empty root. Each empty epoch starts with this root as its only retained anchor. |
| Path `48j..48(j+1)` | Start with the coin. For siblings 0 through 23 use leaf-index bits from least significant to most significant. A zero bit puts the running node on the left. A one bit puts it on the right. |
| Input anchor | Even for a dummy, require a retained root for that series, pool version and epoch. A dummy skips only the membership equality. The empty root is valid only if retained. |
| Envelope 0..1568, 1568..1654, 1654..1670 | KEM ciphertext, GCM encryption of `LE64(value) ‖ blinding[78]`, then the full 16-byte tag. Derive the nonce under §4.2. Omit it from the envelope. |
| Decoded address 0..1665 | `0x02 ‖ X(network_frame) ‖ A[48] ‖ ek[1568]`. Require a canonical ML-KEM-1024 key. |
| Decoded address 1665..1677 | Append the first 12 bytes of `X(address[0..1665])`. |
| Text address 0..2241 | ASCII `pfpq2` followed by unpadded URL-safe Base64 of all 1,677 decoded bytes. |
| Digests 0..48 | Identify the statement for review and admission by `ctx`. The conflict rule in §3.6 still applies. Before PFSH04 activation, detached frames use `PQD1` with `PQC1` chunks and SHA-384. From activation, even mixed batches MUST use `PQD2` with `PQC2` chunks and `X(exact metadata bytes)`. The header and every chunk MUST carry the same digest. Reject wrong or mixed versions. |
| Base fields | `K16 = GF(2)[x]/(x^16 + x^5 + x^3 + x + 1)`. Bit `i` is the coefficient of `x^i`, least significant first. `K = K16[Z]/(Z^2 + Z + x^11)`. Encode `a + bZ` as LE32 with `a` in the low 16 bits and `b` in the high 16. |
| Extension scalars | `E = K[Y]/(Y^12 + Y^3 + Y + (Z + x))`. Each scalar is 48 bytes. Write the twelve `K` coefficients of `Y^0` through `Y^11` in ascending order, including zeros. Concatenate scalars in the listed order without lengths or padding. |
| Novel basis | For each set bit `i` of coefficient index `j`, multiply the basis factors `W_i(u)/W_i(2^i)`. Here `W_i(u)` is the product of `u − a` over `K` words `0 ≤ a < 2^i`. The empty product is one. Column `q` uses the field word `0x00200000 XOR q`. |
| Proof 0..8 | The eight ASCII selector bytes from §2.3. |
| Proof 8..56, 56..104, 4760..4808 | Read the root and `s_g1`. During initialization read ahead to `4760..4808` for `s_mask2`. The initial state is `SHA-512(0x00 ‖ "PFSH04ST" ‖ prefix[32] ‖ statement[467] ‖ root[48] ‖ s_g1[48] ‖ s_mask2[48])` (§2.2). |
| Absorb | Replace the state with `SHA-512(0x00 ‖ "PFS-ABS" ‖ 0x20 ‖ label ‖ state ‖ bytes)`. Labels are ASCII. |
| Squeeze | Compute `SHA-512(counter ‖ "PFS-CH" ‖ 0x20 ‖ 0x20 ‖ label ‖ state)` twice from the same state. Byte 0x00 gives the challenge in the first 48 bytes. Byte 0x01 gives the next state. |
| Proof 104..2840 | Squeeze `C02`. Absorb 19 rounds of 144 bytes each, `(c_0, c_2, c_3)`, under `S100` through `S118`. After each, squeeze the corresponding label from `C03` through `C21`. |
| Proof 2840..2936, 2936..3224, 3224..4760 | Absorb `DEG2C` with `(eval_c1, eval_c2)`, `DEG2Z` with `eval_z[0..5] ‖ eval_zg`, then `RSSP` with `rs_s_prime[0..32]`. These ranges index scalars. Squeeze `C22`, `C23` and `C24` respectively after each absorption. |
| Proof 4808..5576 | Absorb eight rounds of 96 bytes each, `(c_0, c_2)`, under `S200` through `S207`. After each, squeeze the corresponding label from `C25` through `C32`. |
| Proof 5576..5624, 5624..32744, 32744..59864 | Absorb `b_eval` under `BEVAL`, squeeze `C33P`, absorb `VPROX`, squeeze `C33O`, absorb `VOPEN`. `VPROX` and `VOPEN` each carry `D = 565` novel-basis coefficients in order from 0 through `D − 1`. Record all 64 state bytes after initialization, each squeeze and this final absorption (35 checkpoints). |
| Proof 59864..59912 | This is the 48-byte nonce. Form `B[0..192]` by concatenating `SHA-512(byte(c) ‖ "PFS-C4" ‖ 0x20 ‖ 0x20 ‖ final_state[64] ‖ nonce[48])` for `c = 0, 1, 2`. Require `B[0] = B[1] = 0` and `(B[2] & 0x0f) = 0`. Ignore the high four bits of `B[2]`. Bit 0 of the little-endian stream is the low bit of `B[3]`. For `q` from 0 through 51 read bits `[21q, 21q + 21)` as an unsigned integer, least significant bit first. Deduplicate and sort ascending. |
| Proof 59912..59914 | LE16 `c` MUST equal the distinct query count, `1 ≤ c ≤ t`. Read `c` openings in ascending query index order. No index bytes appear on the wire. |
| Opening 0..672 | Write 168 `K` values in increasing active row order. Reserve virtual rows `0, 1, 2, 3, 4, 6, 7, 8, 10, 12, 16, 19, 20, 34, 65, 128` for second sumcheck masks. Fill the first 152 other rows in ascending order with five witness polynomials of 29 subrows each (polynomial first, then subrow), five RS mask rows and two G1 rows. The sorted union is rows 0 through 167. |
| Opening 672..720, 720..768 | Write `b_pcs` then `b_prox`, both in `E`. |
| Proof leaf | For column index `q` use `SHA-512(0x00 ‖ "PFS-LEAF" ‖ LE32(q) ‖ opening[768])[0..48]`. |
| Proof from `59914 + 768c` | Read LE16 `s` then `s` sibling hashes of 48 bytes each. For each level from 0 through 20 visit the distinct touched parents `p = child_pos >> 1` in ascending order. Use known children at `2p` and `2p + 1` as left and right. For a missing child consume the next sibling. Reject a missing hash. |
| Proof parent | Compute `SHA-512(0x00 ‖ "PFS-NODE" ‖ byte(level) ‖ LE32(p) ‖ left[48] ‖ right[48])[0..48]`. All `s` hashes MUST be consumed exactly. The sole level-21 root at position zero MUST equal proof bytes `8..56`. |

## Implementation boundary

**SPEC ONLY / NOT YET IMPLEMENTED** applies to the PFSH04 wire, circuit,
pool and migration throughout this proposal. No v2 activation follows from
the design decisions above. The historical comparisons use `630af73f9`.
For the current [PFSH03 integration](pq-private-payments-integration.md),
the following checks take precedence over historical descriptions of Phase 1.

| Question | Current Rust behavior | What would establish a new protocol |
| --- | --- | --- |
| Can a wallet submit a PFSH04 body? | `PqPayment::parts` in `crates/types/src/pq_payment.rs` requires outer v1 and the PFSH03 magic. `canonical_lengths` tests the supported layout. `verify_spend_auth` in `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs` checks both spend slots. | A distinct decoder, transcript, versioned authorization relation and historical replay vectors are still needed. |
| Does Phase 1 require new consensus bytes? | `tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs` separates `sign` and `sign_deterministic`. See `hedged_and_vector_signatures_verify_for_the_same_context`. `tools/pft-binius-shielded-pq/rust-prover/src/field.rs` uses `kmul32_ct` and fixed-schedule `mul_portable`. | Neither implementation change adds a MAC authorization mode or proves end-to-end timing safety. |
| What limits a batch? | `crates/execution/src/pq_proof_quota.rs` · `check_pq_block_v1` meters individual actions when activated. `crates/node/src/tests/pq_quota_v1.rs` · `reject_split_mixed_and_nonatomic_before_crypto` tests shape rejection. | A quota is no aggregate proof. A new transcript would need independent negative vectors and isolation of mixed invalid inputs. |
| Can a checkpoint replace verification? | `crates/storage/src/pq_pool.rs` · `read_checkpoint` authenticates local recovery data. See `missing_tampered_truncated_checkpoints_fall_back_and_heal`. | A local checkpoint confers no authority to migrate notes between pools. |

### Round 34 sampling and masked Reed–Solomon distance

The PFSH03 baseline uses a custom masked Reed–Solomon PCS with Ligero-style column checks.
Brakedown's theorem cannot be substituted for this protocol. In
`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs`, `DEG_BOUND = 512 + 52 + 1 = 565`.
Two distinct polynomials of degree below 565 agree on at most 564 of the 2,097,152 distinct points.
The minimum distance is at least 2,096,588. The verifier checks both batched polynomials at the
authenticated columns. RS distance alone gives no distance guarantee for an arbitrary committed matrix.

`eval_h_c4` concatenates SHA-512 of `byte(i) || "PFS-C4  " || tr_final[64] || nonce[48]`
for i = 0, 1, 2. Bits are numbered low bit first per byte. Require bits [0,20) zero.
Bits [24,1116) yield 52 independent 21-bit draws **with replacement** in the ideal oracle model.
`verify_with_checkpoints` sorts and deduplicates only the openings. Repeated draws contribute
to the sampling probability. `crates/privacy_binius/src/lib.rs::round34_matches_pfsh02_proximity`
checks the constants and every draw against a separate bit decoder.

For fixed challenges `lp = C33P`, `lo = C33O` and embedded row values `r_i` in a column x,
require both equations in `PFSH02.Proximity.passes` for i = 0,…,162 summed in active-row order.

```text
v_prox(x) = b_prox(x) + lp · b_pcs(x) + Σ lp^(i+2) · r_i
v_open(x) = b_pcs(x) + Σ lo · eq(r_row_p, active_rows[i]) · r_i
```

Two pairs passing on at least 1,048,859 columns each share at least 566 passing columns.
Their two degree-bounded polynomials therefore coincide componentwise. At or below 1,048,858
passing columns, the per-attempt joint event has probability below 2^-71 in the ideal model.
This uniqueness argument alone cannot justify the stronger sampling claim below.

There is also a **fixed-challenge list bound** for the two equations, independent of peeling.
If 87 distinct polynomial pairs each passed on more than √(2Dn) columns, each would pass on
at least 48,681. Two distinct pairs share at most 564 passing columns by the RS root bound.
Their union would contain at least `87 · 48,681 − 3,741 · 564 = 2,125,323` columns, exceeding n.
Thus at most 86 pairs escape the small-agreement estimate at any fixed challenges.
This does not identify their underlying row witnesses across different challenges.

Let A be the set of columns satisfying both equalities before the oracle draw.
There are `|A|^52` successful prefix-and-index tuples among `2^20 · n^52`.
Conditional on the Peel reduction giving `|A|² ≤ 2Dn`, a single attempt succeeds with probability
at most `2^-20 · (2D/n)^26 < 2^-302`. A union bound for at most `2^27` such attempts is
below `2^-275`. This last budget belongs to the honest prover. The verifier cannot enforce it against
an adversary. The estimate excludes bad peeling, batching collisions, oracle compilation and extraction.

| Claim | Pinned Lean declaration under `formal/lean/PFSH02/` | Assumptions |
| --- | --- | --- |
| Distance and sample space | `PFSH02.Proximity.masked_rs_distance`, `PFSH02.Proximity.round34_count` | Field, distinct domain, strict degree bound, fixed set |
| Column test and unique decoding | `PFSH02.Proximity.passes`, `PFSH02.Proximity.unique_pair`, `PFSH02.Proximity.unique_radius_sampling` | Fixed matrix and challenges, degree bounds, ideal sampling for the probability interpretation |
| At most 86 large-agreement pairs | `PFSH02.Proximity.fixed_challenge_list` | Distinct pairs, distinct domain points, same matrix and challenges |
| Grinding and one-attempt arithmetic | `PFSH02.Proximity.round34_grind_bound`, `PFSH02.Params.p34_lt_inv_2_302` | Agreement inequality and uniform prefix/index tuples |
| Candidate list and two openings | `PFSH02.Peel.pfsh02_peel_list_bound`, `PFSH02.DualBinding.lemma2_dual_binding` | Peel sequence and binding hypotheses, including exclusion of bad events |
| Batching | `PFSH02.Params.eps_pt_lt_inv_2_349`, `PFSH02.DualBinding.lemma2_bad_pt_union_bound` | At most 86 candidates, degree 164, extension size 2^384 |

The external correlated-agreement theorem, applicability to the actual masked matrix, full simulator,
quantum extraction and Rust refinement remain review obligations. None of these results certifies the
alternate 82-query candidate or the proposed PFSH04 relation. The historical security companion analyzes
V2 envelopes. The live PFSH03 sender now uses [V3 derivation and randomized Encaps](pq-private-payments-integration.md#63-envelopes-and-trial-decryption).
The KMAC profile in §4 remains a PFSH04 proposal.

## Appendix: Academic Literature & Standards

1. [Succinct Arguments over Towers of Binary Fields (Binius)](https://eprint.iacr.org/2023/1784) — Benjamin E. Diamond, Jim Posen (2023).
2. [FIPS 203: Module-Lattice-Based Key-Encapsulation Mechanism Standard (ML-KEM)](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.203.pdf) — National Institute of Standards and Technology (NIST) (2024).
3. [Scalable, Transparent, and Post-Quantum Secure Computational Integrity (zk-STARKs)](https://eprint.iacr.org/2018/046) — Eli Ben-Sasson, Iddo Bentov, Yinon Horesh, Michael Riabzev (2018).
4. [Lean Ethereum Post-Quantum Roadmap (leanVM & Hash-Based Aggregation)](https://leanroadmap.org/) — Ethereum Consensus Research (2025).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Binary tower commitments need a checked reduction from the actual relation. | PFSH03 encodes its own statement and verifies the Peel construction. | `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs` · `encode_statement`, `verify_binius_proof_abortable_typed` | The proposed larger statement and authorizations require new vectors and analysis. The sampling bound above is conditional. |
| 2. Encapsulation requires checked inputs and a defined randomness interface. | The address validator checks coefficients. The live sender calls randomized Encaps and binds recipient, ciphertext and coin in V3. | `crates/types/src/pq_address.rs` · `validate_ml_kem_1024_ek` and `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs` · `seal_stealth_envelope` | V3 requires updated readers. Recipient anonymity, module validation and backup import checks need separate evidence. |
| 3. Transparent arguments require a concrete low-degree or proximity bound and transcript analysis. | The PFSH03 verifier checks a custom statement with individual proofs. | `crates/privacy_binius/src/lib.rs` · `verify_l1_abortable_classified` | No equivalence to FRI or automatic quantum random-oracle extraction bound for this proposal. |
| 4. Hash-based aggregation aims to amortize verification across participants. | The current meter accounts for proofs and both authorizations per spend. | `crates/types/src/pq_proof_quota.rs` · `PQ_VERIFY_UNITS_INTERNAL`, `PqBlockMeter::charge` | No leanVM integration, independent second verifier or recursive batch acceptance rule. |
