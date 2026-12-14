# Post Fiat L1 private payments

**Historical baseline `db159c4e1`, with current sender changes in §6.3** · `pq-privacy` · `pq_payment_v1` · Outer version 1 · Inner wire PFSH03

**Scope** Controlled rehearsal and devnet. Mainnet promotion remains open.

A payment spends up to two notes of one asset against one retained root. It publishes two serials and two new commitments. A Shield
debits a public account. An Exit credits one. An Internal payment has neither public edge. The proof checks the hidden arithmetic. The
ledger decides whether the root, serials, asset, backing and public effects are admissible together. See
`tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:397-464`, `crates/types/src/pq_payment.rs:157-232` and
`crates/node/src/pq_payment_actions.rs:624-860`.

**Version warning.** The historical PFSH02 description omits both spend signatures. Encoding it today fails both the outer and inner
Rust readers. Use the PFSH03 layout below even on the chain whose name contains `pfsh02`. See `crates/types/src/pq_payment.rs:208-232`
and `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:205-241`.

All repository citations refer to the baseline above. Ranges are inclusive source lines. Wire offsets are zero-based, half-open byte
ranges. Sizes are bytes unless marked otherwise. A test reference identifies what the test checks. Recorded measurements have their own
provenance in §8.

## Implemented Testnet-1 baseline

“Testnet-1” here describes the scope of evaluation. The domain predicate accepts exactly two chain ID and genesis hash pairs. It gives
no permission to a third chain named `postfiat-testnet-1`. Governance must also admit the requested mode at the candidate height.

| Chain ID | Genesis pin | Use |
| --- | --- | --- |
| `postfiat-pfsh02-m1-disposable` | `PQ_REHEARSAL_GENESIS_HASH` | L1 vector domain |
| `postfiat-wan-devnet-2` | `PQ_DEVNET_GENESIS_HASH` | Controlled devnet |

Both identifiers must match the constants in `crates/types/src/shielded_bridge_governance.rs:203-211`. See
`crates/node/src/consensus_artifacts.rs:2377-2400` and `crates/privacy_binius/tests/l1_vectors.rs:14-40`. The
[archived devnet read](../status/chain-state-current.md) records entry, pair append and exit receipts at heights 1912–1914. It
separates those observations from the reported app and release identity. No live build or current activation follows from this snapshot
(`docs/status/chain-state-current.md:128-152`).

### 1. Decode the action

#### 1.1 Outer L1 frame

Integer fields in both payment frames use little-endian encoding. The binary body begins with a 72-byte prefix. Only Shield extends it.
The action pairs `kind = pq_payment_v1` with standard Base64 `body` (`crates/types/src/shielded_bridge_governance.rs:789-790`). See `crates/types/src/pq_payment.rs:8-30`,
`crates/types/src/pq_payment.rs:69-91` and `crates/types/src/pq_payment.rs:248-275`.

| Offset | Width | Field | Admissible value |
| --- | ---: | --- | --- |
| [0,4) | 4 | Magic | ASCII `PFPQ` |
| [4,5) | 1 | Version | 1 |
| [5,6) | 1 | Profile | 2 for issued Internal and Exit, 1 otherwise |
| [6,7) | 1 | Mode | 0 Internal, 1 Shield, 2 Exit |
| [7,55) | 48 | Asset | Zero for PFT, otherwise source-series ID |
| [55,63) | 8 | Read epoch | Input tree of the selected asset |
| [63,71) | 8 | Public PFT fee | Nonzero exactly on issued Shield |
| [71,72) | 1 | Account flag | 1 on Shield, 0 otherwise |
| [72,92) | 20 | Shield source | Nonzero account ID |
| [92,100) | 8 | Shield sequence | Nonzero, next sequence checked at debit |
| [100,2052) | 1,952 | Shield key | ML-DSA-65 public key |
| [2052,5361) | 3,309 | Shield signature | R0-Auth |

The inner record starts at 5,361 on Shield and 72 otherwise. There is no outer length word. The parser rejects issued profile-1 spends
carrying the retired public payer. An archive containing that representation needs its original decoder. An account-free payment still
carries both input keys. See `crates/types/src/pq_payment.rs:125-140`, `crates/types/src/pq_payment.rs:157-210`,
`crates/execution/src/entrypoints.rs:2986-3006` and `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:166-173`.

#### 1.2 Inner PFSH03 frame

| Offset | Width | Field | Interpretation |
| --- | ---: | --- | --- |
| [0,8) | 8 | Magic | `PFSH03\0\0` |
| [8,56) | 48 | `anchor` | Common input root |
| [56,64) | 8 | `v_mint` | Positive exactly on Shield |
| [64,72) | 8 | `v_unshield` | Positive exactly on Exit |
| [72,104) | 32 | Destination | Twelve zero bytes then a nonzero canonical account ID on Exit, all zero otherwise |
| [104,112) | 8 | `fee` | Inner fee in units of the selected asset |
| [112,208) | 96 | `sn0`, `sn1` | Two 48-byte nullifiers |
| [208,304) | 96 | `coin_out0`, `coin_out1` | Two 48-byte commitments |
| [304,1974) | 1,670 | `env0` | Delivery for output 0 |
| [1974,3644) | 1,670 | `env1` | Delivery for output 1 |
| [3644,5596) | 1,952 | `pk_in0` | Spend key 0 |
| [5596,7548) | 1,952 | `pk_in1` | Spend key 1 |
| [7548,10857) | 3,309 | `sig_in0` | Spend signature 0 |
| [10857,14166) | 3,309 | `sig_in1` | Spend signature 1 |
| [14166,14170) | 4 | `proof_len` | Nonzero u32 |
| [14170,end) | variable | Proof | Exactly `proof_len` bytes on L1 |

The serializer writes both keys before either signature. The parser requires exact exhaustion and rejects a public exit plus fee that
overflows u64. The issued Shield inner fee must be zero. See `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:11-44`,
`tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:153-178`, `crates/types/src/pq_payment.rs:33-40` and
`crates/types/src/pq_payment.rs:208-233`.

**Standalone distinction.** A positive standalone mint appends its public key and signature after the proof. The L1 reader disables
that suffix. A standalone verification success cannot authorize L1 settlement. See
`tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:181-190`, `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:228-241` and
`crates/privacy_binius/src/lib.rs:24-45`.

#### 1.3 Reading an old PFSH02 trace

The [security companion](../security/peel-binius-shielded-pq-payments.md) retains two generations. Its §1.2 describes the historical
format through `env1` with magic `PFSH02\0\0`, then the length at [3644,3648), proof, and the standalone mint suffix if applicable. Its
digest domain ends in `TXCTX-V2`. The later spend authorization section introduces the extra 10,522 bytes. Keep the generations
separate when interpreting old results.

| Quantity | Historical PFSH02 | Parser at this commit |
| --- | ---: | ---: |
| Bytes before proof | 3,648 | 14,170 |
| Maximum standalone non-mint | 140,476 | 150,998 |
| Maximum standalone signed mint | 145,737 | 156,259 |
| Archive ceiling | 149,130 | 160,000 |

Historical definitions and arithmetic appear in `docs/security/peel-binius-shielded-pq-payments.md:309-331` and
`docs/security/peel-binius-shielded-pq-payments.md:1191-1208`. Compare `docs/security/peel-binius-shielded-pq-payments.md:878-887`,
`tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:26-45` and `tools/pft-binius-shielded-pq/check_math.py:487-498`. The historical
column is for archive identification only.

### 2. Bind the payment to a chain and authorize it

Write `||` for byte concatenation. Quoted strings are literal ASCII. Let `prefix` include the outer fields through the account flag
and, on Shield, the source, sequence and public key. Omit the account signature. Use the chain ID's byte length, raw genesis digest and
literal pool ID (`crates/types/src/pq_payment.rs:23`, `crates/types/src/pq_payment.rs:46-60`, `crates/types/src/pq_payment.rs:77-104`).

```
raw = SHA-384("PFT-SH-TXCTX-V3" || inner[0:7548])
ctx = SHA-384("PFT-SH-L1-CONTEXT-V1" || LE64(len(chain_id)) || chain_id
              || genesis[48] || LE32(protocol) || "PFT-PQ-SHIELDED-POOL-V1"
              || prefix || raw)
```

The unsigned inner header binds both envelopes, both keys and the exit destination. Replacing the asset, read epoch, fee terms or chain
changes `ctx` even if the inner record stays byte-identical. See `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:86-150` and
`crates/types/src/pq_payment.rs:93-104`.

#### 2.1 R0-Auth for deposits

The account signs the following byte string. The source is the raw 20-byte ID. The framed context length is four bytes.

```
"PFT-SH-MINT-AUTH-V2" || source || raw || LE32(48) || ctx
```

The signer checks the intended mint and fee, recomputes each commitment from its local opening and compares each locally sealed
envelope. The verifier derives the source from the supplied key and verifies the signature. The public debit remains a separate state
transition (§5). See `crates/types/src/pq_payment.rs:106-122`, `crates/privacy_binius/src/lib.rs:152-189` and
`crates/privacy_binius/src/lib.rs:105-122`.

#### 2.2 R0-SpendAuth for every input

For slot `i` in {0,1}, let `pk_hash_i = SHAKE256(0x04 || pk_in_i, 48 bytes)`. Each
[FIPS 204 ML-DSA-65](https://csrc.nist.gov/pubs/fips/204/final) signature covers the following 48-byte digest under the ML-DSA context
`postfiat-l1-v2/tx/v1`.

```
SHA-384("PFT-SH-SPEND-AUTH-V3" || byte(i) || pk_hash_i || ctx)
```

Both slots sign, including freshly generated zero-value dummy inputs. Live spend signing uses hedged randomness. Deterministic signing is a fixture path. See `live_payment_refreshes_kem_and_authorizations` in `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs`. The verifier
reconstructs the slot and key hash. Swapping signatures changes the signed message. See
`tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:15`, `tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:72-111`,
`tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:138-150`, `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:426-447`
and `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:493-519`.

The L1 verifier replaces the raw context in the statement, checks both spend signatures and then calls the proof verifier. The circuit
uses the public key hashes and private `r_pk` values to reconstruct input owners. A signature alone establishes neither membership nor
value conservation. See `crates/privacy_binius/src/lib.rs:71-133`, `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:77-83` and
`tools/pft-binius-shielded-pq/rust-prover/src/circuit.rs:208-233`.

**Why stateless signatures?** A restored wallet and an older copy can both believe a one-time signing index is unused. Stateful
XMSS-style signing such as leanSig on the [Lean Ethereum roadmap](https://leanroadmap.org/) would require coordination across those copies. ML-DSA
avoids that particular signing state. It still costs 5,261 bytes per slot and exposes repeated spend keys. Wallets must still
coordinate pending payments (§6). See `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:11-24` and
`crates/privacy_binius_wallet/src/wallet.rs:260-282`.

### 3. Prove the note transition

#### 3.1 What the circuit checks

Use `H` for [FIPS 202 SHAKE256](https://csrc.nist.gov/pubs/fips/202/final) with 48 bytes of output. The one-byte domains and
fixed-width encodings are defined in `tools/pft-binius-shielded-pq/rust-prover/src/shake256.rs:15-30` and
`tools/pft-binius-shielded-pq/rust-prover/src/shake256.rs:161-225`.

```
A       = H(0x00 || pk_hash || r_pk)
Coin    = H(0x01 || A || LE64(value) || R[78])
SN      = H(0x02 || r_pk || Coin)
Parent  = H(0x03 || left || right)
pk_hash = H(0x04 || pk_dsa)
```

For a real input the wallet derives the keypair and `r_pk`, opens its coin in the selected tree and computes the serial. For a dummy it
constructs a fresh coin of value zero. The dummy gate relaxes the root equality while forcing zero value. Output owners, values,
blinders, directions and dummy bits are private witness data. See `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:397-447`,
`tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:520-542`, `tools/pft-binius-shielded-pq/rust-prover/src/circuit.rs:42-60` and
`tools/pft-binius-shielded-pq/rust-prover/src/circuit.rs:626-718`.

```
v_in0 + v_in1 + v_mint = v_out0 + v_out1 + (v_unshield + fee)
```

The public parenthesis must fit u64. Each side then sums at most three u64 values, so 66 bits suffice. The final carry matters.
Equality modulo a field characteristic would not enforce this integer invariant. See
`tools/pft-binius-shielded-pq/rust-prover/src/circuit.rs:720-859`, `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:375-377`
and `formal/lean/PFSH02/Params.lean:97-100`.

#### 3.2 Why a fixed binary circuit

[Binius](https://eprint.iacr.org/2023/1784.pdf) supplies the comparison for committing tiny-field multilinears. Here each witness
column stores bits. Packing 32 bits per field word has zero bit-to-prime-field embedding overhead. XOR is addition. The only quadratic
row terms are the five cyclic Chi products `(1 + B[x+1]) B[x+2]` with indices modulo five. Packing, masking, sumcheck and opening
verification still cost work. See `tools/pft-binius-shielded-pq/rust-prover/src/circuit.rs:10-15`,
`tools/pft-binius-shielded-pq/rust-prover/src/field.rs:570-575` and
`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:1184-1202`.

| Active row range | Count | Purpose |
| --- | ---: | --- |
| [0,430080) | 430,080 | 56 Keccak-f[1600] permutations × 7,680 |
| [430080,439296) | 9,216 | Merkle left/right selection |
| [439296,445440) | 6,144 | Sibling bits |
| [445440,445888) | 448 | Dummy value and root gates |
| [445888,446146) | 258 | Four adder segments of 64, 65, 64 and 65 rows |
| [446146,447014) | 868 | 4,338 private bits across five columns |

The row counts sum to **447,014 active rows** in a domain of 2^19 rows. Eight permutations handle note data and two depth-24 paths add 48.
The row constants and adder construction resolve the older count in the file header. See
`tools/pft-binius-shielded-pq/rust-prover/src/circuit.rs:25-61`, `tools/pft-binius-shielded-pq/rust-prover/src/circuit.rs:464-497` and
`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:2340-2346`.

The [zk-STARK paper](https://eprint.iacr.org/2018/046.pdf) motivates transparent verification with sublinear work for large
computations. That paper does not require a prime-field AIR or Poseidon. Native Chi keeps the payment hash identical inside and outside
the proof and retains the standardized SHAKE256 primitive. This choice trades generality for a small set of gate types. It establishes
no STARK scaling result for batches of payments. With a prime-field AIR, bit-oriented Keccak would need explicit bit
constraints or a different hash. Poseidon would change the commitments and the hash assumptions.

A general-purpose leanVM would also need a machine execution relation. The fixed circuit limits review to the note, path and arithmetic
wiring. The cost is rigidity. Another input anchor or an in-circuit asset tag would change the statement or relation. Here asset
isolation depends on the L1 context and ledger (§5). See `tools/pft-binius-shielded-pq/rust-prover/src/circuit.rs:97-142` and
`crates/node/src/pq_pool_state.rs:83-108`.

#### 3.3 Field representation and dispatch

The tower is `GF(2) ⊂ K_16 ⊂ K_32 ⊂ E = GF(2^384)`. The code calls `K_32` simply `K`. An E element serializes as twelve little-endian
u32 limbs in coefficient order.

| Field | Defining polynomial over the preceding field |
| --- | --- |
| `K_16` | `x^16 + x^5 + x^3 + x + 1` (`0x1002B`) |
| `K_32` | `Z^2 + Z + 0x0800` |
| `E` | `Y^12 + Y^3 + Y + 0x00010002` |

See `tools/pft-binius-shielded-pq/rust-prover/src/field.rs:1-9`, `tools/pft-binius-shielded-pq/rust-prover/src/field.rs:16-22` and
`tools/pft-binius-shielded-pq/rust-prover/src/field.rs:759-774`.

In `tools/pft-binius-shielded-pq/rust-prover/src/field.rs`, `kmul_portable` uses `kmul32_ct`.
The fixed multiplication and inversion chains replace the historical log and antilog lookups.
`E::mul` dispatches to x86-64 PCLMULQDQ with SSE4.1 or AArch64 PMULL with the AES
feature when available outside the portable build. `mul_portable` uses a fixed Karatsuba
schedule. Source-level control flow alone cannot establish timing properties of the
compiled wallet. See `published_statements_verify_on_this_arithmetic_backend` in
`crates/privacy_binius/src/lib.rs`.

#### 3.4 Commitment, masking and proximity

| Quantity | Implemented value | Source |
| --- | --- | --- |
| Message domain H | 512 columns, `V_9` | `tools/pft-binius-shielded-pq/rust-prover/src/field.rs:7-10` |
| Code domain L | `2^21 + V_21` in K, 2,097,152 points | `tools/pft-binius-shielded-pq/rust-prover/src/field.rs:7-10`, `tools/pft-binius-shielded-pq/rust-prover/src/field.rs:20-22` |
| Query count and degree bound | `t = 52`, `D = 512 + t + 1 = 565`, degree < D | `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:79-86` |
| Virtual matrix | 256 rows, 163 active K rows | `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:90-98` |
| Witness | 5 × 28 packed rows | `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:1184-1202` |
| Ring-switch masks | 160 random E elements in 5 K rows | `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:1204-1222` |
| First sumcheck | 76 coefficients and 2 masks in 2 K rows | `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:1224-1248` |
| Second sumcheck | 16 K rows in 8 pairs | `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:1250-1267` |

The 23 masking rows above are part of the 163. Each K row gets 53 fresh high coefficients after interpolation on H. These terms vanish
on H in the novel basis. Two additional E polynomials, `B_pcs` and `B_prox`, each receive 565 random coefficients. Each committed
column therefore contains 163 K words and two E values. See `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:1269-1295`,
`tools/pft-binius-shielded-pq/rust-prover/src/field.rs:224-232`, `tools/pft-binius-shielded-pq/rust-prover/src/field.rs:474-484` and
`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:190-205`.

**Peel(M) is an analysis of proximity.** The verifier checks two polynomials at sampled points. It never constructs the greedy list.
For rate `ρ = 565 / 2,097,152`, Appendix A.1 peels while remaining support exceeds `2D` and a tuple agrees on at least
`√(2D × support)` points. The list bound is `⌊√(2/ρ)⌋ = 86`. The curve argument uses `m′ = 3`. These are proof assumptions and bounds,
separate from the 52 queries. See `docs/security/peel-binius-shielded-pq-payments.md:1324-1339`,
`tools/pft-binius-shielded-pq/check_math.py:317-336` and `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:2251-2294`.

The Brakedown lineage of Binius motivates a comparison with published Reed–Solomon proximity bounds. It does not certify this
particular list argument, dual opening, or masking scheme. There is no switch to a 68-query verifier in these constants. The number 68
also occurs in the security calculation as a count of programmed oracle calls (`tools/pft-binius-shielded-pq/check_math.py:375-379`).

### 4. Reconstruct the proof

#### 4.1 Fiat–Shamir transcript

The 408-byte statement concatenates the anchor, two serials, two output coins, LE64 mint, exit and fee, the 48-byte context and two key
hashes. Use `ctx` for L1 and `raw` for a standalone fixture. See `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:162-176`
and `crates/privacy_binius/src/lib.rs:105-132`.

The compiler models one oracle with three SHA-512 blocks, each prefixed by its counter byte 0, 1 or 2. Calls compute only the blocks
needed. The proof tree hashes indexed leaves and position-bound nodes with `PFS-LEAF` and `PFS-NODE`, taking 48 bytes of block zero.
The ledger tree instead uses the tagged SHAKE256 parent from §3.1. See
`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:179-226` and `crates/types/src/pq_tree.rs:16-24`.

1. Initialize 64 bytes of state from block zero on `PFS-STMT`, statement, proof root, `s_g1` and `s_mask2`. Absorbs use `"PFS-ABS "`,
   subtag, old state and E values. Squeezes use `"PFS-CH  "`, subtag and state. Take the first 48 bytes of block zero for the challenge
   and all of block one for the next state (`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:232-278`).
2. Draw `C02` for constraint batching. Replay 19 first-sumcheck rounds using `C03` through `C21`, then `DEG2C/C22` and `DEG2Z/C23`.
   Absorb `RSSP` before `C24`. Replay eight second-sumcheck rounds with `C25` through `C32`
   (`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:2033-2092`).
3. Absorb `BEVAL`, draw `C33P`, absorb `VPROX`, draw `C33O`, then absorb `VOPEN`. Thus the opening challenge depends on the proximity
   response (`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:2094-2099`).
4. Hash `"PFS-C4  "`, final state and a 48-byte nonce. Require 20 low zero bits. Starting at bit 24 read 52 little-endian 21-bit
   indices, sort and deduplicate. Require exactly that many opened columns. The prover caps its search at 2^27 attempts. The verifier
   checks the submitted nonce (`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:281-336`,
   `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:1836-1868`,
   `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:2101-2113`).

After that filter the verifier checks ring switching, circuit evaluation and sumcheck one, then sumcheck two and the H-domain inner
product. It reconstructs the pruned Merkle tree and checks both polynomials on every opened column. Missing or surplus siblings fail
verification. See `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:2115-2193`,
`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:2199-2249` and
`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:2251-2296`.

#### 4.2 Proof length is variable

| Serialized order | Size calculation |
| --- | ---: |
| `PFSHPK01` and proof root | 8 + 48 |
| `s_g1`, SC1 triples, evaluations, ring-switch response | (1 + 57 + 8 + 32) × 48 |
| `s_mask2`, SC2 pairs, `b_eval`, proximity and opening coefficients | (1 + 16 + 1 + 2 × 565) × 48 |
| Nonce and LE16 column count | 48 + 2 |
| `c` opened columns | `c × (163 × 4 + 2 × 48)` |
| LE16 sibling count and `s` siblings | `2 + 48s` |

**Proof bytes = 59,916 + 748c + 48s.** The reader accepts counts `1 ≤ c ≤ 52` and `s ≤ 52 × 21` before checking the actual paths. The
maximum pruned sibling count is tighter. For 52 distinct columns it is `2 + Σ min(2^j,52) − 52 = 792` over levels `j = 1…20`. Thus the
proof ceiling is **136,828**, giving **150,998** with the inner prefix. The complete L1 binary maxima before archive framing are
**151,070** without an account and **156,359** with one. See `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:79-100`,
`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:339-415`,
`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:466-498`, `tools/pft-binius-shielded-pq/check_math.py:478-497` and
`crates/types/src/pq_payment.rs:8-18`.

### 5. Settle against the ordered ledger

#### 5.1 Activation and block budgets

Select the rules at the candidate height, including during replay.
`check_pq_block_with_pricing` in `crates/node/src/consensus_artifacts.rs` selects
`check_legacy_pq_block` before quota activation. The legacy path accumulates attempted
proofs and bytes across batches. Under the active rule, a block containing a PQ payment
must contain exactly one shielded batch, atomic and entirely PQ. The batch ID, permitted
domain, activation and mode are checked before settlement. See
`crates/execution/src/pq_proof_quota.rs` · `check_pq_block_v1` and
`crates/node/src/tests/pq_quota_v1.rs` · `reject_split_mixed_and_nonatomic_before_crypto`.

| Resource | Rule | Source |
| --- | --- | --- |
| Request, inner body, archived payment | 1,048,576, 150,998 and 160,000 bytes respectively | `crates/types/src/pq_payment.rs` · `REQUEST_LIMIT`, `INNER_LIMIT`, `ARCHIVE_LIMIT` |
| Launch quota | 4 proofs, 640,000 archive bytes, 1,024 verification units | `crates/types/src/pq_proof_quota.rs` · `PQ_QUOTA_LAUNCH_PROOFS`, `PQ_QUOTA_LAUNCH_BYTES`, `PQ_QUOTA_LAUNCH_VERIFY_UNITS` |
| Governed upper bounds | 16 proofs, 2,560,000 archive bytes, 4,096 verification units. The applicable quota can be lower. | Same file · `pq_block_quota_at`, `PqBlockMeter::charge` |
| Per action | Internal and Exit cost 250 verification units and two account units. Shield costs 255 and three. Anchored effects also consume the account budget. | Same file · `PQ_VERIFY_UNITS_INTERNAL`, `PQ_VERIFY_UNITS_SHIELD` and `check_pq_block_v1` above |
| Local verification | Consensus waits for a permit. Admission can return busy. Operator policy sets concurrency. | `crates/node/src/pq_payment_actions.rs` · `VerificationSlot::acquire` |

For example, four Shields consume 1,020 verification units. They still have to fit
the proof count, charged archive size, shared account and transport budgets.
`archive_charge` and `check_transport_budget` in `crates/types/src/pq_proof_quota.rs`
count different encodings. The transport check adds the binary batch, encoded effects and a reserve of 65,536 plus 42,000 bytes per validator. Batch and frame ceilings are 3,000,000 and 4,194,304 bytes respectively. A cache hit buys no additional capacity. Verification
can run concurrently, but it still requires one proof per payment.

#### 5.2 Pool isolation and rollover

The asset selector is public because `Coin` has no denomination. A reserve for another issue cannot back this payment. The node takes
the read epoch from the action and the write epoch and index from that asset's head. It prepares a candidate pair, verifies the
statement and publishes state only after account and fee checks. The precheck can reject conflicts without proof work
(`crates/node/src/pq_pool_state.rs:10-74`, `crates/node/src/pq_pool_state.rs:83-108`, `crates/node/src/pq_payment_actions.rs:833-860`).

| Invariant | Enforcement |
| --- | --- |
| Parent page and output position match the selected asset's current state | `crates/types/src/pq_tree.rs:586-599` |
| The common anchor belongs to the specified current or frozen epoch | `crates/types/src/pq_tree.rs:600-611` |
| Capacity for a pair, distinct fresh serials, distinct fresh nonzero commitments, valid envelope framing | `crates/types/src/pq_tree.rs:612-631` |
| Global serial and commitment indexes include both slots across assets and epochs | `crates/types/src/pq_tree.rs:71-473`, `crates/types/src/pq_tree.rs:650-665` |
| Pair roots, frontier, frozen history, reserves and index digests enter committed state | `crates/types/src/pq_tree.rs:667-712`, `crates/node/src/state_commitment.rs:2796-2846` |

A depth-24 tree starts with a zero leaf and recursively hashed empty subtrees. Keep the latest 256 anchors, initially including the
empty root. Only the root after the pair enters the window. At 16,777,216 leaves, freeze that window and advance to an empty successor.
An old root can fund new outputs in a later epoch. Two notes from different epochs cannot supply separate roots in one payment. See
`crates/types/src/pq_tree.rs:11-35`, `crates/types/src/pq_tree.rs:59-66`, `crates/types/src/pq_tree.rs:667-685` and
`crates/privacy_binius_wallet/src/wallet.rs:783-825`.

The rollover test illustrates the distinction. The mixed-input vector passes proof verification but fails settlement with
`pq_unknown_anchor`. A separate epoch-0 spend appends at index 0 of epoch 2 (`crates/node/src/tests/pq_pool_state.rs:257-275`).

#### 5.3 Backing and fees

For each asset, compute `outflow = exit + inner_fee` with checked u64 addition. Compute `reserve′ = reserve + mint − outflow` using
u128 intermediates and checked conversion back to u64. Accumulate gross ingress, exits and fees separately. Reject underflow and
overflow. See `crates/types/src/pq_payment.rs:290-300` and `crates/types/src/pq_tree.rs:632-649`.

| Mode | Public movement | Fee treatment |
| --- | --- | --- |
| Native Shield | Debit mint from source | Inner PFT fee burns from pool |
| Native Internal or Exit | Credit exit amount only on Exit | Inner PFT fee burns from pool |
| Issued Shield | Debit full issue amount from trustline | Public PFT fee burns, inner fee zero |
| Issued Internal or Exit | Credit same issue only on Exit | Exact inner fee moves to that series' `collected_private_fees` |

For pricing v1, `effective_pq_fee_requirements_v1` and `check_pq_fee_terms_v1` in `crates/execution/src/pq_proof_quota.rs` apply the mode multiplier to the base amount. The 32-block pricing epoch, eight-block grace and 20,000 basis point Exit multiplier ceiling are defined in `crates/types/src/pq_proof_quota.rs`. See `scaled_fees_and_epoch_bounds` in the execution module. A new native recipient adds the creation fee to the minimum and must meet reserve. Issued spends
report zero PFT fees. Collector custody and shielded reserves count toward issued supply. See
`crates/execution/src/entrypoints.rs:139`, `crates/execution/src/entrypoints.rs:3026-3063`,
`crates/node/src/pq_payment_actions.rs:538-563`, `crates/node/src/pq_payment_actions.rs:750-860`,
`crates/execution/src/issued_asset_ledger_helpers.rs:1688-1701` and `crates/node/src/state_commitment.rs:1150-1167`.

Shield requires a funded source, the next sequence and a matching key if already registered. The debit records the key. The stricter
helper requiring an already pinned key exists separately from the ordinary debit helper. The first debit therefore still depends on the
20-byte address binding (`crates/node/src/pq_payment_actions.rs:762-766`, `crates/execution/src/entrypoints.rs:2981-3024`).

Only `PQ_REHEARSAL_ISSUE` passes the settlement issue check. The archival fixture selector accepted for Shield fee checking does not
pass that check. Validate family consistency, NAV status, disclosure policy, active route, bucket and exact source series. Backing must
cover the larger of pre- and post-payment reserve plus collector custody. See `crates/types/src/shielded_bridge_governance.rs:220-222`,
`crates/node/src/pq_payment_actions.rs:463-534`, `crates/node/src/pq_payment_actions.rs:548-555` and
`crates/node/src/pq_payment_actions.rs:783-813`.

Issued debits and credits require a funded non-issuer holder and matching trustline. Enforce authorization when required, reject frozen
lines and respect the credit limit (`crates/execution/src/issued_asset_ledger_helpers.rs:1404-1417`,
`crates/execution/src/issued_asset_ledger_helpers.rs:1971-2005`).

**Worked example from the accounting test.** Shield 30 issued atoms and burn 3 public PFT atoms. Pay with a 2-atom
issued fee, then exit 7 after the fee changes to 1. Reserve moves from 30 to 28 to 20 and the collector from 0 to 2 to 3.
The original 30 now consist of 20 in reserve, 3 in custody and 7 returned to a public line. The test asserts series supply
100 and family supply 110 (`crates/node/src/tests/pq_payment_accounting.rs:942-969`, `crates/node/src/tests/pq_payment_accounting.rs:1034-1058`).

#### 5.4 Pauses, redemption and route expiry

The fee kind `pq_payment_rehearsal_v1:fee:<atoms>` (exposed in wallet/governance tooling as `pq_issued_fee`) requires canonical positive
decimal u64 atoms (e.g., `1` atom = `0.000001 pfUSDC` on 6-decimal pfUSDC rehearsal runs for payerless `profile 2` issued Internal and Exit
spends). The amendment value controls activation. After pricing, a bare nonzero replacement is rejected. Signed fee governance and subsequent bare schedules require registry
checks. See `crates/types/src/shielded_bridge_governance.rs:183-195`, `crates/types/src/shielded_bridge_governance.rs:213-217`,
`crates/types/src/shielded_bridge_governance.rs:2252-2282`, `crates/node/src/execution_actions.rs:2315-2323` and
`crates/node/src/consensus_artifacts.rs:4124-4137`.

| State at inclusion | Effect |
| --- | --- |
| Never activated | All modes closed |
| Active | Shield and Internal open subject to settlement checks. Exit also requires no freeze |
| Standard pause after activation | Shield and Internal closed. Exit remains eligible. Issued Exit uses the last effective non-paused fee if available |
| Emergency exit freeze | Exit blocked through the specified height inclusive. Zero lifts the freeze |

The freeze quorum for positive validator count `n` is `min(n, ⌊5n/6⌋ + 1)`. The end height may be at most 604,800 blocks past
inclusion. See `crates/types/src/shielded_bridge_governance.rs:172-181`, `crates/types/src/shielded_bridge_governance.rs:2284-2409` and
`crates/node/src/consensus_artifacts.rs:4494-4518`.

**Wind-down constraint.** A pause can stop deposits while exits continue to accrue issued fees during an unresolved wind-down. Governance withdrawal via
`pq_private_fee_withdraw_v1:<recipient>` requires an active pool, usable route, collector balance and eligible line. The selector
chooses the latest eligible route and fails at its expiry height. It has no reserve argument. A pause alone cannot finish the drain.
See `crates/types/src/shielded_bridge_governance.rs:1858-1906`, `crates/node/src/execution_actions.rs:2397-2412` and
`crates/node/src/pq_payment_actions.rs:568-621`.

Keep the original backing usable until both balances reach zero at a finalized paused tip. If reactivation is needed for withdrawal,
check again for intervening deposits. With fee F a single note needs at least F + 1 atoms to exit one, provided the sum fits. Lost keys,
any unavailable holder and isolated dust can prevent closure. Treat remaining custody as an unresolved liability
(`crates/privacy_binius_wallet/src/wallet.rs:775-825`, `crates/types/src/pq_tree.rs:639-649`).

### 6. Deliver and recover a note

#### 6.1 Deterministic software wallet

Recovery version 1 starts with 48 OS-random bytes, a birthday checkpoint, account, first index and count in 1…256. The network frame is
the chain ID and 48-byte genesis, each prefixed by a big-endian u32 byte length. Define `F(x) = BE32(len(x)) || x`. See
`crates/privacy_binius_wallet/src/wallet.rs:186-230` and `crates/types/src/pq_address.rs:25-35`.

```
PRK  = HMAC-SHA-384("postfiat/pq-wallet/v1/hkdf-salt", seed)
info = F(label) || network_frame || F(BE32(account)) || F(BE32(index))
T1   = HMAC-SHA-384(PRK, info || 0x01)
T2   = HMAC-SHA-384(PRK, T1 || info || 0x02)
```

HKDF expansion with `postfiat/pq-wallet/v1/spend` uses T1. SHAKE256 with `PFT-SH-SPEND-DSA-SEED-V3` and `PFT-SH-SPEND-RPK-V3` derives
the 32-byte signature key seed and 48-byte `r_pk`. With `postfiat/pq-wallet/v1/kem`, split the first 64 bytes of `T1 || T2` into
32-byte `d` and `z` for ML-KEM-1024 `keygen_from_seed`. See `crates/privacy_binius_wallet/src/keys.rs:7`,
`crates/privacy_binius_wallet/src/keys.rs:26-68`, `tools/pft-binius-shielded-pq/rust-prover/src/shake256.rs:170-188`,
`tools/pft-binius-shielded-pq/rust-prover/src/mint_auth.rs:115-130` and `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:61-75`.

**Why Category 5?** Archived envelopes can be collected now for later decryption. [FIPS 203](https://csrc.nist.gov/pubs/fips/203/final)
places ML-KEM-1024 in its highest security category. The cost is a large ciphertext on every output. Deterministic derivation lets a
backup recover the scan keys. Compromise of that backup also exposes past deliveries. There is no forward secrecy or implied
cryptographic module validation. Both lockfiles resolve `fips203` to **0.4.3** (`Cargo.lock:1538-1539`,
`tools/pft-binius-shielded-pq/rust-prover/Cargo.lock:137-138`).

#### 6.2 Receive address

`pfpq1` plus unpadded Base64url of 1,677 bytes gives 2,241 characters. The checksum covers all preceding decoded bytes.

| Decoded offset | Value |
| --- | --- |
| [0,1) | Version 1 |
| [1,49) | SHA-384 of the network frame |
| [49,97) | Owner commitment A |
| [97,1665) | ML-KEM-1024 encapsulation key |
| [1665,1677) | First 12 bytes of SHA-384 over [0,1665) |

Both encode and decode enforce the FIPS 203 §7.2 modulus condition. Each three-byte chunk of the first 1,536 key bytes yields two
12-bit coefficients. Reject either at or above 3,329. The final 32 bytes are `rho`. A checksum cannot override this check. WASM
`pq_check_address` calls the shared decoder. The native payment path also decodes before proving
(`crates/types/src/pq_address.rs:5-23`, `crates/types/src/pq_address.rs:37-66`, `crates/wallet_wasm/src/lib.rs:1168-1192`,
`crates/privacy_binius_wallet/src/keys.rs:73-76`, `crates/privacy_binius_wallet/src/wallet.rs:721-727`).

#### 6.3 Envelopes and trial decryption

| Offset in each `env0` or `env1` | Width | Value |
| --- | ---: | --- |
| [0,1568) | 1,568 | ML-KEM-1024 ciphertext `ct` |
| [1568,1654) | 86 | AES-256-GCM encryption of `LE64(value)` followed by `R[78]` |
| [1654,1670) | 16 | GCM authentication tag |

Live sends parse the recipient key, then call the provider's randomized ML-KEM-1024 `try_encaps`
([FIPS 203, Algorithm 17](https://csrc.nist.gov/pubs/fips/203/final)). Failure aborts sealing.
Only explicit deterministic fixture generation reproduces seeded V2 envelopes. The live V3 key schedule uses
[SP 800-56C Rev. 2, §5](https://csrc.nist.gov/pubs/sp/800/56/c/r2/final) extraction followed by
[SP 800-108 Rev. 1, §4.1](https://csrc.nist.gov/pubs/sp/800/108/r1/upd1/final) counter mode.
HMAC below uses SHA-384, labels are ASCII, lengths are in bits and BE32 is unsigned big endian.

```
PRK = HMAC(48 zero bytes, ss)
context = SHA384(ek) || ct || Coin
D(label, L) = HMAC(PRK, BE32(1) || label || 0x00 || context || BE32(L))
key   = D("PFT-SH-KEM-KEY-V3", 256)[0:32]
nonce = D("PFT-SH-KEM-NONCE-V3", 96)[0:12]
```

Each field has a fixed width. Coin is also the GCM associated data. The envelope has no version byte.
After V3 authentication failure, readers try historical `HMAC(ss, label || ct || Coin)` with
`PFT-SH-KEM-KEY-V2` and `PFT-SH-KEM-NONCE-V2` and the same truncations. Both paths require
the commitment check. Upgrade readers before enabling V3 senders. V2-only wallets cannot discover new notes.
See `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs` (`seal_envelope`, `derive_aead_key_nonce`,
`try_scan_output`) and `tools/pft-binius-shielded-pq/go-verifier/cmd/delivery/main.go` (`deriveV3`, `tryOpen`).

Scanning parses the typed decapsulation key and ciphertext, decapsulates, authenticates, checks plaintext length and recomputes the
coin with the local owner. Failure yields no note. The ledger checks envelope length and digest. Binding ciphertext bytes to a proof
cannot establish delivery. A sender can leave a valid commitment that the recipient cannot recover. See
`tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:85-118`, `crates/types/src/pq_payment.rs:311-336` and
`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:162-176`.

#### 6.4 Recovery and uncertain submissions

The CLI reads a trusted validator checkpoint and can fetch pages separately. The wallet rebuilds frontiers, compares epoch and root
coverage, trials local keys and indexes positive notes by serial. Witnesses are reconstructed locally. A matching root only
authenticates history relative to the chosen checkpoint (`python/postfiat_rpc/pq_wallet.py:70-124`,
`crates/privacy_binius_wallet/src/wallet.rs:347-419`, `crates/privacy_binius_wallet/src/wallet.rs:435-479`,
`crates/privacy_binius_wallet/src/tree.rs:81-136`).

For issued Pay or Unshield, the CLI requests the series fee and refuses a manual override. The node quotes for next-height Exit
eligibility. A quote during a pause therefore says nothing about permission to Pay. See
`crates/node/src/private_pool_reads.rs:555-600`, `crates/node/src/private_pool_reads.rs:706-726` and
`python/postfiat_rpc/pq_wallet.py:252-265`.

The wallet shuffles slots, proves with OS randomness, verifies locally and records the payment, serials, review terms and action hash.
The service saves state before returning. The browser checks the receive address and compares the prepared public terms through WASM.
See `crates/privacy_binius_wallet/src/wallet.rs:873-947`, `crates/privacy_binius_wallet/src/wallet.rs:986-1004`,
`crates/privacy_binius_wallet/src/service.rs:88-104`, `wallet-web/src/components/PqPayments.jsx:94-117` and
`crates/wallet_wasm/src/lib.rs:1195-1219`.

After a lost reply, poll the intent or retry the saved action by hash using its stored receipt capability. A replacement must share the required real inputs, and the ledger's spent serial rule permits at most one competing attempt to settle. Local
admission reserves the unsigned statement, serials, outputs and any payer/sequence. Expiry of the 64-block queue reservation does not
spend a serial. See `python/postfiat_rpc/pq_wallet.py:127-147`, `crates/privacy_binius_wallet/src/wallet.rs:638-676`,
`crates/privacy_binius_wallet/src/wallet.rs:959-970`, `crates/node/src/private_action_admission.rs:262-307` and
`crates/node/src/private_action_admission.rs:1358-1372`.

A retired issued spend imported from the old pending field is quarantined. Its serials stay excluded from selection.
Reconcile the original order before treating a new transfer as independent (`crates/privacy_binius_wallet/src/wallet.rs:121-143`,
`crates/privacy_binius_wallet/src/wallet.rs:289-306`, `crates/privacy_binius_wallet/src/wallet.rs:789-796`).

Keep one current spending copy and preserve `wallet.enc` while attempts remain unresolved. The encrypted backup stores recovery data
only. Restoring starts at the birthday with empty attempts and resets the change cursor. The store uses owner checks, an external
32-byte wrapping key, AES-256-GCM with distinct state and recovery tags, and synced temporary-file replacement
(`crates/privacy_binius_wallet/src/storage.rs:19-57`, `crates/privacy_binius_wallet/src/storage.rs:60-107`,
`crates/privacy_binius_wallet/src/service.rs:8-13`, `crates/privacy_binius_wallet/src/service.rs:44-69`,
`crates/privacy_binius_wallet/src/wallet.rs:232-282`).

### 7. Security and formal verification boundaries

| Property | What the design relies on | Residual risk |
| --- | --- | --- |
| Conservation | Extraction of a valid opening and correct ledger transition | Signatures cannot rule out counterfeit value if extraction fails. See `docs/security/peel-binius-shielded-pq-payments.md:889-897`, `formal/lean/PFSH02/ValueConservation.lean:177-185` |
| Witness privacy | Joint distribution of masked responses, opened columns and compiled transcript | The written simulator conditions on exceptional challenges. See `docs/security/peel-binius-shielded-pq-payments.md:1850-1882` |
| Recipient privacy | KEM confidentiality, recipient indistinguishability under active scanning (IK-CCA), HMAC PRF and authenticated encryption | FIPS 203 alone supplies no anonymity theorem for this envelope. See `docs/security/peel-binius-shielded-pq-payments.md:1002-1013`, `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:92-117` |
| Unlinkability | Independent keys and sufficient activity in the selected series | Static addresses or wrapping the change cursor can repeat public spend keys. Asset, fee, anchor and public edges remain visible. See `crates/privacy_binius_wallet/src/wallet.rs:260-287`, `tools/pft-binius-shielded-pq/rust-prover/src/wire.rs:156-171`, `crates/types/src/pq_payment.rs:78-90` |
| Receipt access | Gateway capability binding on payerless submissions | The gateway still processes the wire and can observe timing. Protect its local records. See `wallet-proxy/private-actions.js:483-519`, `wallet-proxy/private-actions.js:667-691`, `wallet-proxy/private-actions.js:748-755` |

| Observer | Directly observable fields |
| --- | --- |
| Chain observer | Depositor and deposit amount, exit destination and amount, asset, fee, time, tree, spent serials and output commitments. Sparse activity can link payments. |
| Gateway operator | Authenticated login, network address, timing and exact action during the request; payerless spends bind an independent receipt capability to the saved intent hash and wire. |
| Validator you connect to | Immediate peer address, timing, action and pool or receipt reads; direct account queries identify the account and admission RPC reads expose the node record for a known intent ID. |

#### 7.1 What Lean establishes

The ten imports in `formal/lean/PFSH02.lean` include the PFSH03 sampling model.
`formal/lean/PFSH02/lean-check.toml` pins theorem types, dependencies and modeled sources.
Run `scripts/check-lean-formal-proofs --pfsh02 --strict-sources` with Mathlib v4.20.0.
Source hashes detect changes. They cannot prove equivalence to Rust.

| Argument | Formal result | Boundary |
| --- | --- | --- |
| Parameters | Both wire margins and the 66-bit ceiling, `formal/lean/PFSH02/Params.lean:71-100` | Arithmetic on specified constants |
| Sampling | `PFSH02.Proximity.masked_rs_distance`, `round34_count`, `round34_grind_bound` in `formal/lean/PFSH02/Proximity.lean` | Fixed agreement set and uniform draws as detailed in [the parameter analysis](pq-private-payments-v4-pfsh04.md#round-34-sampling-and-masked-reedsolomon-distance) |
| Proximity | List bound for a `PeelSeq` and curve hypotheses, `formal/lean/PFSH02/Peel.lean:155-166`, `formal/lean/PFSH02/Peel.lean:212-235` | Requires the sequence hypotheses and external curve theorem |
| Binding | Polynomial agreement and subfield inheritance, `formal/lean/PFSH02/DualBinding.lean:160-175`, `formal/lean/PFSH02/DualBinding.lean:203-216` | Abstract fields and polynomials |
| Quantum random oracle | Operator norm bounds and amplitude telescoping, `formal/lean/PFSH02/Rank3Op.lean:355-367`, `formal/lean/PFSH02/CompressedOracle.lean:279-290` | The per-query step inequality is a hypothesis |
| SHA-512 blocks | Slice projection and list length, `formal/lean/PFSH02/CompressedOracle.lean:338-344` | No proof that SHA-512 realizes an ideal oracle |
| Zero knowledge | Unopened-leaf and simulator bijections, `formal/lean/PFSH02/ZeroKnowledge.lean:44-57`, `formal/lean/PFSH02/ZeroKnowledge.lean:141-156` | Does not instantiate every distribution in the compiled protocol |
| Accounting | Invariant preservation and joint conservation, `formal/lean/PFSH02/ValueConservation.lean:177-185`, `formal/lean/PFSH02/ValueConservation.lean:401-428` | Assumes collision freedom and valid modeled steps |
| Appendix A.4 | Overlay case split, `formal/lean/PFSH02/ConjectureA4.lean:396-419` | No general simulation-extractability claim |
| PFSH03 | Key or collision cases and a multi-transaction hybrid, `formal/lean/PFSH02/AuthAndPrivacy.lean:192-211`, `formal/lean/PFSH02/AuthAndPrivacy.lean:243-257` | Requires a matching extracted coin and a per-game advantage bound respectively |

In particular, `pfsh03_theorem4_zero_appA4` returns its hypothesis `hBound` verbatim. The written authorization argument avoids
Appendix A.4 but retains unmodified-oracle extraction, signature and hash assumptions. Do not infer a concrete system security level
from this theorem. See `formal/lean/PFSH02/AuthAndPrivacy.lean:224-234` and
`docs/security/peel-binius-shielded-pq-payments.md:889-902`.

The conditional CI job invokes `scripts/check-lean-formal-proofs --pfsh02`. Its presence documents the check. Its outcome for this
commit is unverified. See `.github/workflows/lean-formal-verification.yml:145-148`,
`.github/workflows/lean-formal-verification.yml:181-190` and `formal/lean/README.md:90-100`.

### 8. Reproducible evidence

#### 8.1 Binary vectors

For each committed L1 body, skip the outer frame using byte 71. Read `proof_len` at inner offset 14,166. Within the proof, read `c` at
59,912 and `s` at `59,914 + 748c`. All eight vectors have `c = 52`. The following are byte counts from the blobs, before archive
framing. The manifest pins the blobs and the Rust and Go tests consume the same set (`tools/pft-binius-shielded-pq/SHA256SUMS:22-29`,
`crates/privacy_binius/tests/l1_vectors.rs:17-44`, `tools/pft-binius-shielded-pq/go-verifier/l1_profile_test.go:9-51`,
`tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:393-414`).

| Vector | Profile | Siblings | Proof | Body |
| --- | ---: | ---: | ---: | ---: |
| `pft-shield.bin` | 1 | 749 | 134,764 | 154,295 |
| `pft-topup.bin` | 1 | 754 | 135,004 | 154,535 |
| `pft-pay.bin` | 1 | 761 | 135,340 | 149,582 |
| `pft-exit.bin` | 1 | 748 | 134,716 | 148,958 |
| `pfusdc-shield.bin` | 1 | 725 | 133,612 | 153,143 |
| `pfusdc-topup.bin` | 1 | 732 | 133,948 | 153,479 |
| `pfusdc-pay.bin` | 2 | 761 | 135,340 | 149,582 |
| `pfusdc-exit.bin` | 2 | 747 | 134,668 | 148,910 |

#### 8.2 Recorded checks and regression coverage

The saved circuit report records Z3 `unsat` for conservation, Merkle selection, dummy gating and Chi/Iota, plus the PFSH03 wiring
check. It reports 42,444 Group C constraints in the Rust/Go/Python comparison. See
`tools/pft-binius-shielded-pq/circuit_equivalence.json:2-11`, `tools/pft-binius-shielded-pq/verify_circuit_equivalence.py:356-380` and
`tools/pft-binius-shielded-pq/verify_circuit_equivalence.py:470-482`.

| Regression question | Test source |
| --- | --- |
| Do dispatched E products match portable arithmetic on the sampled inputs? | `tools/pft-binius-shielded-pq/rust-prover/src/field.rs:1485-1503` |
| Does the initial transcript match the published hop? | `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs:2340-2357` |
| Does changing a signature, key or slot fail? | `tools/pft-binius-shielded-pq/rust-prover/src/main.rs:598-616` |
| Does a valid checksum rescue an invalid KEM coefficient? | `crates/types/src/pq_address.rs:127-162`, `wallet-web/src/lib/wasm-pq-address-fips203.test.js:27-60` |
| Can one batch reset the block quota? | `crates/node/src/tests/pq_payment_activation.rs:159-215` |
| Can old inputs spend after two rollovers? | `crates/node/src/tests/pq_pool_state.rs:203-288` |
| Does the collector stay in supply until withdrawal and reconcile afterward? | `crates/node/src/tests/pq_payment_accounting.rs:1034-1060`, `crates/node/src/tests/pq_payment_accounting.rs:1094-1110` |
| Do paused exits, freeze expiry and early lift differ? | `crates/node/src/tests/pq_payment_activation.rs:841-862`, `crates/node/src/tests/pq_payment_activation.rs:945-974` |

#### 8.3 Keep timing populations separate

The Rust standalone benchmark warms up, constructs a two-real-input payment, serializes and parses it, then times `ledger.verify_tx` on
the parsed transaction. Verification excludes parsing, L1 account settlement, persistence and networking. Each file reports ten trials.
Times below are median / p95 / maximum in milliseconds, rounded to two decimals. See
`tools/pft-binius-shielded-pq/rust-prover/src/main.rs:791-835` and `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs:690-735`.

| Prover threads | Create payment | Verify on one core | Archived results |
| ---: | ---: | ---: | --- |
| 16 | 2,711.07 / 2,807.35 / 2,807.35 | 20.86 / 21.49 / 21.49 | `tools/pft-binius-shielded-pq/bench_results.json:2-13` |
| 1 | 24,618.41 / 26,813.82 / 26,813.82 | 20.89 / 31.98 / 31.98 | `tools/pft-binius-shielded-pq/rust_1core_bench.json:2-13` |

The node benchmark instead decodes and simulates batches over 1,024 synthetic pairs, clears the verification cache and takes 21 samples
per cell with warm and cold variants (`crates/node/src/tests/pq_payment_activation.rs:345-426`).

**Historical M8 only.** Candidate `f0a44680` recorded a 979.44 ms four-proof loopback round and replayed 30 blocks on six replicas.
Portable single-action maxima of 50.23 ms and 55.32 ms exceeded the 50 ms engineering budget on a shared AMD EPYC VM. The archived run
used earlier framing and fee rules. The pre-activation compatibility check and workspace gate also failed there. These figures cannot
qualify the present verifier or establish WAN throughput. See `docs/evidence/pq-private-payments-m8/rehearsal-record.md:1-12`,
`docs/evidence/pq-private-payments-m8/rehearsal-record.md:68-83`, `docs/evidence/pq-private-payments-m8/rehearsal-record.md:98`,
`docs/evidence/pq-private-payments-m8/test-report.md:120-131` and `docs/evidence/pq-private-payments-m8/test-report.md:190-194`.

## Non-waivable pre-mainnet security and scaling gates

**SPEC ONLY / NOT YET IMPLEMENTED** applies to proposed changes in this checklist. Unchecked reviews are outstanding evidence requirements.

These are release criteria outside Testnet-1 scope. Each remains open until the evidence below exists for the same candidate. They
assign no new wire version, deployment height, throughput or security guarantee.

### Cryptography and interoperability

- [ ] **Proximity and extraction.** Compare against a peer-reviewed Brakedown-RS baseline before freezing parameters. Map field, rate,
  distance, list bound, query sampling and both opening equations to published hypotheses. Independently review Peel(M), the full
  quantum random-oracle model (QROM) extraction argument and the step bound in §7. Reject a parameter set whose concrete loss cannot be
  justified.
- [ ] **Zero knowledge.** Obtain an external honest-verifier zero-knowledge (HVZK) audit of all masks, exceptional challenges, repeated
  openings, nonce search and the compiled multi-proof simulator. Trace each Lean hypothesis to code, a proved lemma or an explicit
  external assumption.
- [ ] **FIPS 203 and errata.** Retain [§7.2 address checks](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.203.pdf). Verify every encapsulation path and §7.3 ciphertext and decapsulation-key
  lengths plus the embedded-key hash check. Reconcile the pinned crate with the
  [NIST planning note and errata](https://csrc.nist.gov/pubs/fips/203/final). Gate CI on official ACVP vectors for key generation,
  encapsulation, decapsulation and implicit rejection. Exercise malformed keys across clients, including packaged WASM address
  validation.
- [ ] **Envelope composition.** Review the V3 extract-and-expand schedule against [SP 800-227](https://csrc.nist.gov/pubs/sp/800/227/final).
  Require independent vectors, nonce analysis and recovery of historical V2 ciphertexts. Review recipient anonymity under active
  scanning and disclosure after key compromise separately from KEM confidentiality.
- [ ] **Timing review.** Verify the new portable arithmetic against independent vectors and audit generated code, decapsulation and trial-decryption timing on each supported architecture.
- [ ] **Independent verification.** Require a clean-room verifier from an independent team to reproduce the transcript, accept shared
  vectors and reject malformed encodings, changed domains and invalid openings. Resolve any disagreement before release.

### Scale, custody and activation

- [ ] **Aggregation.** Qualify `pq_batch_v2` against individual settlement. Require equivalent ordered effects, per-asset isolation,
  duplicate rejection, full data availability and attributable failure on mixed valid and invalid inputs. Measure total bytes including
  authorizations.
- [ ] **Propagation.** Demonstrate digest-first P2P propagation with bounded queues, duplicate suppression, missing-body recovery and
  verification before voting. Measure bandwidth, storage growth and WAN finality under sustained load and delayed peers.
- [ ] **Hardware.** Before parameter freeze and again on release builds, benchmark bare-metal AMD and Intel x86-64 and ARM64. Record
  actual dispatch, portable and accelerated builds, cold and warm acceptance and late rejection for both assets. Report latency
  distributions, peak memory and persistence separately. Demonstrate the §8 single-core budget and the applicable full-block deadline under
  representative concurrent traffic.
- [ ] **Institutional privacy.** Demonstrate scoped viewing keys and auditable disclosure without spend authority. Test key reuse,
  restore, thin pools and undeliverable notes. Keep unsupported policies closed.
- [ ] **Custody and recovery.** Rehearse route expiry and succession, outstanding exits, stranded dust and collector drain through
  restart. Require supply reconciliation and original-backing redemption. Resolve first-debit key pinning and simultaneous wallet
  restores.
- [ ] **Release decision.** Replay exact retained archives across the upgrade, test signed snapshot recovery and verify both wallet
  surfaces. Require a green release suite, independent review and explicit activation approval. The historical
  [review package](../evidence/pq-private-payments-m8/external-review-package.md) records the earlier scope (`docs/evidence/pq-private-payments-m8/external-review-package.md:1-9`).

## Interpreting verification and restart results

The Rust verifier distinguishes a bad payment from an interrupted local job.
`verify_l1_abortable_classified` in `crates/privacy_binius/src/lib.rs` reports
encoding, public-flow, proof and abort outcomes. In `crates/node/src/pq_payment_actions.rs`,
`finish` can retain a completed verdict even if an admission deadline expires.
An abort returns `AdmissionTimeout` or `LocalUnavailable` without poisoning
the invalid cache. See `l1_faults_and_abort` and
`fail_fast_dos_rejects_bad_sig_bad_pow_and_aborts_siblings` in the verifier crate.

For a restart, `read_checkpoint` and `reusable_checkpoint` in
`crates/storage/src/pq_pool.rs` concern local authenticated pool recovery.
See `missing_tampered_truncated_checkpoints_fall_back_and_heal` and
`missing_or_invalid_key_never_permits_checkpoint_reads_or_writes`.
Price history has its own recovery path in `crates/execution/src/pq_proof_quota.rs`
(`recover_pq_pricing`, `verify_pq_pricing_checkpoint`). A cache hit or fast
reopen does not waive serial uniqueness, settlement or archival accounting.

**SPEC ONLY / NOT YET IMPLEMENTED** — PFSH04 authorization and pool migration,
proof aggregation, a separate clean-room consensus verifier and a demonstrated
end-to-end post-quantum security bound for the compiled protocol. The
arithmetic changes address the old lookup path. They do not establish a
constant-time wallet, anonymous trial decryption or zero knowledge after
conditioning on all public outputs and transcript challenges.

## Appendix: Academic Literature & Standards

1. [Succinct Arguments over Towers of Binary Fields (Binius)](https://eprint.iacr.org/2023/1784) — Benjamin E. Diamond, Jim Posen (2023).
2. [FIPS 203: Module-Lattice-Based Key-Encapsulation Mechanism Standard (ML-KEM)](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.203.pdf) — National Institute of Standards and Technology (NIST) (2024).
3. [Scalable, Transparent, and Post-Quantum Secure Computational Integrity (zk-STARKs)](https://eprint.iacr.org/2018/046) — Eli Ben-Sasson, Iddo Bentov, Yinon Horesh, Michael Riabzev (2018).
4. [Lean Ethereum Post-Quantum Roadmap (leanVM & Hash-Based Aggregation)](https://leanroadmap.org/) — Ethereum Consensus Research (2025).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Binary-field proximity proofs depend on the actual code, opening distribution and transcript. | The verifier checks the project-specific Peel proof over a fixed relation. | `tools/pft-binius-shielded-pq/rust-prover/src/binius_pcs.rs` · `verify_with_checkpoints`, `test_binius_shielded_prove_verify_roundtrip` | The paper supplies no automatic theorem for 52 queries, masking or grinding in this implementation. |
| 2. ML-KEM key encodings must meet modulus and length conditions. | The address check rejects coefficients at or above 3,329. The sender derives AEAD material using separate HMAC labels. | `crates/types/src/pq_address.rs` · `rejects_non_canonical_ml_kem_1024_coefficients_at_start_middle_and_end` and `tools/pft-binius-shielded-pq/rust-prover/src/payment.rs` · `derive_aead_key_nonce` | This covers neither certification of the randomness source nor recipient anonymity, every decapsulation key check or the KDF composition. |
| 3. Transparent proof security depends on soundness of the reduction and challenge sampling. | The host verifies public flows and spend signatures before accepting an individual proof. | `crates/privacy_binius/src/lib.rs` · `verify_l1_abortable_classified` | The custom PCS is distinct from a STARK implementation. Quantum extraction and simulator error remain conditional. |
| 4. Aggregation should reduce replicated work and preserve independent verification. | Shared quotas bound individual actions and transport without aggregating proofs. | `crates/execution/src/pq_proof_quota.rs` · `check_pq_block_v1` and `crates/node/src/tests/pq_quota_v1.rs` · `fastpay_and_pq_share_account_limit` | Bytes and verification still scale with individual payments. No aggregate failure localization or multi-client equivalence claim. |
