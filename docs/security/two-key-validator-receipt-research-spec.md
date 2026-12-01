# Two-Key Validator Receipt: Security Model and Proofs

**Status:** Written 30 November 2026; corrected 1 December 2026. The proofs
have been checked by reading, three times, and not by a machine (Section 7):

- **Proof check, round 1** (30 November): re-derived L1 to L7 and T1 to T6,
  found no forged receipt, and reported six points (P01 to P06). All six were
  corrected in commit `f2419e7fe`.
- **Proof check, round 2** (1 December), by a different reader who wrote its
  own proof sketches before reading the proofs: no findings. T1 to T6 hold as
  proven within the stated game and assumptions; P01 to P06 are closed.
- **Final read** (1 December), against the code on `main`: every proof step
  follows; it asked for seven corrections of status, stale facts and wording.
  This revision makes them and changes no claim or proof; it has not itself
  been re-read.

**Still open:** a machine check of the parts that fit one (L1 to L4 in a
proof assistant, T1 to T5 in a symbolic tool; open question 2), and the Text
Improvement Harness full gate, whose first run stopped after 14 of 15 judge
answers and gave no gate score. The document is locked only after that gate.

**Date:** 2026-11-30, corrected 2026-12-01

**Decision owner:** Post Fiat

**Subject:** the two-key validator receipt added in pull request #352
([specification](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/validator-two-key-receipt-v1.md),
[shared vectors](https://github.com/postfiatorg/postfiatl1v2/blob/main/docs/specs/vectors/validator-two-key-receipt-v1.json),
[`crates/node/src/validator_receipt.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/node/src/validator_receipt.rs),
[`crates/types/src/genesis_registry.rs`](https://github.com/postfiatorg/postfiatl1v2/blob/main/crates/types/src/genesis_registry.rs)).

**Related:** [Testnet genesis and launch specification §3.2](../architecture/l1v2-testnet-genesis-and-launch-spec.md#32-identity-bridge-fork-key-l1v2-key)
and the validator transition plan ("What carries over", STEP 2 and STEP 3) on
the `docs/big-milestone` branch.

## Abstract

An operator of the old (XRPL-derived) Post Fiat network proves that one
statement is endorsed by two keys: the old validator master key (Ed25519 or
secp256k1, signed with the standard `validator-keys sign`) and a new ML-DSA-65
validator key for the new chain. Both keys sign the same byte string `M`. `M`
names both keys, the chain, the genesis round, the deadline ledger, an expiry,
an optional Task Node account and a date. A consumer, such as the genesis
registry builder or Task Node, uses accepted receipts to decide who is eligible
for a seat and who is owed back pay.

This paper states twelve numbered assumptions, defines the signed bytes
exactly, and proves six claims, T1 to T6. In plain words, under those
assumptions and as long as no secret key has leaked:

- A receipt is accepted for an old key or a new key only if that key's owner
  signed exactly that receipt's `M` (T1, T3).
- Nothing else a key has signed counts as a receipt on its own: not
  old-network objects such as manifests and validations, domain attestations
  or Task Node login challenges, and not new-key signatures made for other
  purposes (T2, T3b).
- If an operator signed receipts for one chain and genesis round only, no
  receipt for its old key is accepted for another chain or round; and a
  receipt is refused unless its expiry is later than the deadline time the
  consumer gives (T4).
- A receipt with any signed field changed is accepted with an original key
  still in it only if that key's owner signed the changed `M` (T5).
- The consumer rule gives each old key at most one seat and one back-pay
  count, whatever the order in which receipts arrive, and holds every conflict
  for a manual decision instead of picking a winner. If an honest operator
  signed receipts for this scope naming only its own new key and account, and
  the consumer holds one of them and checks both signatures, an attacker cannot
  put that operator on hold or change its new key or account (T6).

The counting rule is exact; every other result holds except with the small
probability of forging a signature or finding a SHA-256 collision. The proofs
let the attacker ask the honest key holders to sign anything, except that it
must hand over the body behind any receipt message it asks to have signed
(D11). The chain-and-round result, the statement that the owner signed the
expiry, and the no-hold result use those bodies, so they are not proven for a
receipt message signed without its body.

Two limits matter most (the full list is under "What is not claimed"). First,
a valid receipt shows that the owner *signed* `M`, not that the owner
*understood* it: an operator who signs a message prepared by someone else can
give away its seat, so an operator should sign only an `M` it printed itself
from its own body file. Second, the check never compares the deadline ledger
a receipt names with the consumer's own, so an accepted receipt does not show
that the ledger it names is the consumer's deadline ledger, or that it is
finalized.

## 1. The problem in plain words

The new chain does not trust the old network's validator list. It needs a
different link: proof that whoever ran validator `nH...` on the old network
also holds a particular new post-quantum key. That link decides money (back
pay) and power (a seat in the starting validator set). The link must survive
four kinds of pressure:

1. **Someone else claims my record.** An attacker knows every public key and
   every receipt ever published. They must not be able to make a receipt for my
   old key that names their new key or their account.
2. **An old signature is reused.** My old key has signed many things over the
   years: validator manifests, perhaps validations, a domain attestation, a
   Task Node login challenge. None of those may count as a receipt.
3. **A receipt is moved.** A receipt made for one test chain or one genesis
   round must not be accepted for another, and an expired one must not count.
4. **A receipt is counted twice.** Two receipts for the same old key, or a
   copy of one, must not produce two seats or double back pay.

The engineering answer is short: both keys sign one message that names
everything that matters, with a prefix nobody uses for anything else. This
paper writes out why that answer works, under which assumptions, and where it
stops working.

## 2. The model

### 2.1 Who can do what

| Party | What it holds | What it can do |
| --- | --- | --- |
| Honest operator | The secret of one old master key `K` and of one new ML-DSA-65 key `P`. | Prints `M` from its own body file, checks the readable summary, signs `M` with `validator-keys sign` on the old machine, signs `M` with the new key through `validator-receipt-make`, and publishes the receipt. |
| Attacker | Every public value: all public keys, all published receipts, the old ledger history, the vectors, the code. Its own keys, as many as it likes. | Can ask any operator to sign any byte string with the old key through `validator-keys sign` (a chosen-message oracle). Can ask any new key to sign any `(context, message)` pair (a stronger oracle than reality gives). In the game (D11), an old-key query beginning with the receipt prefix and a new-key query under `ctx*` must come with a valid body for that message. Can submit any bytes to any consumer. Cannot read a secret key of an honest operator (Assumption A11). |
| Helper | Nothing secret. | Hands an operator a message to sign. In the model, an operator signing a helper's message is exactly one oracle query by the attacker; if the message begins with the receipt prefix, the game also requires the helper's body for it (D11). |
| Consumer | Its own pinned chain ID `c*`, genesis round `r*`, list of old master keys and deadline close time `N` (Assumption A12). | Runs the check (Definition D8) with those values, then applies the consumer rule (Definition D10). Examples: the genesis registry builder, Task Node. |

D11 is a body-aware chosen-message game. The attacker chooses its oracle
inputs, but receipt-prefixed old-key queries and new-key queries under `ctx*`
must include a valid body witness. This is a restriction of the game, not a
check performed by `validator-keys sign`, which signs any text it is given.
T1 and T3's fresh-message arguments, and T5's comparison of two supplied
receipt bodies, do not require that restriction. The body-level collision
reductions given here for T4 and T6(d) additionally require the relevant
signing-query bodies to be available. They are not proofs for unrestricted
opaque-message signing interactions, such as an operator signing a
receipt-prefixed text that a helper assembled around an opaque 32-byte digest
without handing over any body.

### 2.2 Assumptions

Each assumption is numbered and used by name in the proofs. Section 8 says what
breaks if each one is false.

- **A1 (Ed25519 unforgeability).** Ed25519 as in RFC 8032, with verification
  as `ed25519_dalek::VerifyingKey::verify_strict` (version 2.2.0) and weak
  (small-order) public keys refused, is existentially unforgeable under
  chosen-message attack (EUF-CMA) against classical adversaries. Write
  `ε_Ed(τ, q)` for the best success probability of an adversary that runs in
  time `τ` and makes `q` signing queries.
- **A2 (XRPL secp256k1 unforgeability).** The hash-then-sign scheme
  `Sign(sk, X) = ECDSA-secp256k1(sk, SHA512Half(X))`, where `SHA512Half(X)` is
  the first 32 bytes of SHA-512(X), is EUF-CMA against classical adversaries
  when verified by standard ECDSA verification over `SHA512Half(X)`. Write
  `ε_secp(τ, q)`. Signatures are strict DER with low-S, as `validator-keys sign`
  emits.
- **A3 (ML-DSA-65 unforgeability with context).** ML-DSA-65 as in FIPS 204
  (pure mode, with context string) is EUF-CMA where a query is a pair
  `(ctx, X)` and a forgery is a valid signature on a pair never queried. Write
  `ε_ML(τ, q)`.
- **A4 (SHA-256 collision resistance).** No adversary finds two different byte
  strings with the same SHA-256 digest except with probability `ε_CR(τ)`.
- **A5 (SHA-512Half collision resistance).** No adversary finds `X ≠ X'` with
  `SHA512Half(X) = SHA512Half(X')`. No proof below uses A5 directly. It is a
  necessary condition of A2 (a collision `X ≠ X'` gives a forgery: query `X`,
  output the same signature on `X'`), and it is listed so that a reader can see
  that A2 bundles it.
- **A6 (implementation conformance).** The Rust code computes exactly the bytes
  and decisions of Definitions D1 to D8: the body parse, `B`, `H`, `C`, `M`, the
  base58check decoding, and the order and content of the checks.
- **A7 (library conformance).** `ed25519-dalek` 2.2.0; `k256` 0.13.4 with
  `ecdsa` 0.16.9 and `der` 0.7.10 (strict DER parsing, the low-S check and
  prehash verification); and the repository's ML-DSA-65 provider over the
  vendored `third_party/fips204` (0.4.6) implement the algorithms named in A1
  to A3. `sha2` implements SHA-256 and SHA-512, and `bs58` 0.5.1 implements
  standard base58 decoding with the XRPL alphabet.
- **A8 (prefix discipline).** No holder of an old master key has signed, or
  will sign, a byte string that begins with ASCII `L1V2_IDENTITY_RECEIPT_V1:`
  for any purpose other than this receipt.
- **A9 (old-key signing surface).** Every signature an old master key has made
  is one of: (i) `validator-keys sign` over operator-supplied text (the oracle),
  including unattended use such as the Dynamic UNL scoring sidecar
  (`validator-scoring-sidecar`, `commit.py` and `reveal.py`), which signs its
  commit and reveal payloads, canonical JSON beginning with `{`, on validator
  hosts; (ii) a signature by `postfiatd` (the old network's fork of `rippled`)
  or `validator-keys` over an object framed by an XRPL hash prefix (manifests;
  validations and proposals when a validator runs without a token); (iii) a
  domain attestation by `validator-keys`; (iv) a signature over Task Node's
  `pf-tasknode:` challenge; (v) a signature over the 32-byte `fork_message` of
  the earlier genesis specification §3.2. When a secp256k1 key signs a 32-byte
  digest directly (the `postfiatd` digest path), that digest is
  `SHA512Half(X)` of a message `X` of form (ii), so the signature is
  `Sign(sk, X)` in the sense of A2. No old key has signed an attacker-chosen
  raw digest. Sources: in `postfiatd` at `0085a1ff8` (10 October 2026),
  `src/libxrpl/protocol/SecretKey.cpp` `sign` signs Ed25519 over the raw bytes
  and secp256k1 with ECDSA over their `SHA512Half`, and
  `cmake/RippledValidatorKeys.cmake` builds `validator-keys-tool` at
  `05742108` (5 September 2025), whose `sign` passes the operator's text to
  that function and whose domain attestation is the text of form (iii).
- **A10 (new-key context discipline).** The context string
  `ctx* = postfiat-l1-v2/validator-two-key-receipt/v1` (43 bytes) is used only
  by `validator-receipt-make`, which signs only `M(b)` for the body `b` it was
  given. On 30 November 2026 the string occurs in `validator_receipt.rs` and the
  vector generator only; every other ML-DSA use in the repository has a
  different context or the empty context.
- **A11 (key secrecy).** Honest operators' secret keys were generated honestly
  and are never revealed to the attacker. The attacker uses them only through
  the oracles of Section 2.1.
- **A12 (consumer inputs).** The consumer's `c*`, `r*`, list of old master keys
  and deadline close time `N` come from its own pinned history and are correct.
  They are never taken from a receipt.

A1 and A2 are classical assumptions. A large quantum computer breaks both
(Section 8).

## 3. Definitions

Notation: `||` is byte concatenation, `|X|` is the length of `X` in bytes,
`hex(X)` is lowercase hexadecimal, and ASCII strings stand for their bytes.

**D1 (body).** A body is a tuple of ten values

```text
b = (v, K, P, c, r, h, s, e, a, t)
```

where `v` is the version (must equal 1); `K` is the 33-byte old master key
(first byte `0xED` followed by an Ed25519 key, or `0x02`/`0x03` followed by a
compressed secp256k1 x-coordinate); `P` is the 1952-byte ML-DSA-65 public key;
`c` is the chain ID and `r` the genesis-round ID (nonempty UTF-8, at most 256
bytes each); `h` is the 32-byte deadline ledger hash; `s` and `e` are the
deadline ledger sequence and expiry close time (integers from 1 to 2^62); `a`
is the Task Node account (0 to 256 characters from `A-Z a-z 0-9 _ - : .`); and
`t` is a valid Gregorian date `YYYY-MM-DD`. These ten values are the **signed
fields**. The JSON body also carries `domain`, which must equal the constant
`L1V2_IDENTITY_RECEIPT_V1`. The JSON body is a text representation of `b`: two
JSON texts that parse to the same tuple (different whitespace, key order or
string escapes) are the same body.

**D2 (identity body bytes `B`).** `B(b)` is the eight-entry CBOR map written by
`GenesisCborWriter` in `GenesisIdentityReceiptBodyV1::canonical_bytes`:

```text
B(b) = A8
       01 enc_uint(v)
       02 58 21 K
       03 59 07 A0 P
       04 enc_text(c)
       05 enc_text(r)
       06 58 20 h
       07 enc_uint(s)
       08 enc_uint(e)
```

Here `enc_uint(x)` is the CBOR head of major type 0 with argument `x`, and
`enc_text(x)` is the head of major type 3 with argument `|x|` followed by the
bytes of `x`. A head is one byte when the argument is below 24, otherwise one
byte followed by the argument in 1, 2, 4 or 8 big-endian bytes, the shortest
that fits.

**D3 (identity digest `H`).** With the 24-byte label `L = L1V2_IDENTITY_RECEIPT_V1`,

```text
H(b) = SHA-256( 00 18 || L || B(b) )
```

This is `receipt_hash()`, reported as `identity_receipt_digest`.

**D4 (envelope `C`).**

```text
C(b) = 83 || 58 20 || H(b) || enc_text(a) || 6A || t
```

a three-element CBOR array: a 32-byte string, the account and the 10-byte date.

**D5 (signed message `M`).**

```text
M(b) = "L1V2_IDENTITY_RECEIPT_V1:" || hex(C(b))
```

The prefix is 25 bytes. By D4, `|C(b)| = 1 + 2 + 32 + |enc_text(a)| + 1 + 10
= 46 + |enc_text(a)|`, and `|enc_text(a)| ≥ 1` (one head byte when `a` is
empty), so `|C(b)| ≥ 47` and `|M(b)| = 25 + 2·|C(b)| ≥ 119`.
The receipt identifier is `receipt_id = SHA-256(M(b))`. A **receipt message**
is any byte string that begins with the 25-byte prefix
`L1V2_IDENTITY_RECEIPT_V1:`; every `M(b)` is one.

**D6 (old-key verification).** `V_old(K, X, σ)` accepts if and only if
`|hex σ| ≤ 144` and either

- `K[0] = 0xED`, `σ` is 64 bytes, and Ed25519 `verify_strict` accepts `σ` on
  `X` under the public key `K[1..33]`; or
- `K[0] ∈ {0x02, 0x03}`, `σ` parses as strict DER into the ECDSA pair
  `(r_σ, s_σ)`, `s_σ ≤ n/2` (low-S, `n` the group order), and ECDSA
  verification accepts `(r_σ, s_σ)` on the digest `SHA512Half(X)` under `K`.

**D7 (new-key verification).** `V_new(P, X, σ)` accepts if and only if `σ` is
3309 bytes (6618 hex characters) and FIPS 204 `ML-DSA.Verify(P, X, σ, ctx*)`
accepts. FIPS 204 verifies against the internal message
`X' = 00 || byte(|ctx*|) || ctx* || X`.

**D8 (check and valid receipt).** A receipt is the closed JSON object
`R = (schema, body, σ_old, σ_new)`. An expectation is `E = (c*, K*, r*, N)`
with `N` optional. `Check(R, E)` runs, in this order, and refuses at the first
failure (Figure 3):

1. size at most 32 KiB; closed JSON parse (no unknown or duplicate fields, no
   floats for integers, no trailing data);
2. `schema = postfiat.validator_two_key_receipt.v1`;
3. body syntax: domain constant, `v = 1`, account characters and length, date,
   old key decodes (as described after this list), new key is exactly 3904 lowercase hex
   characters, deadline hash is exactly 64 lowercase hex characters, and the
   registry's range checks on `c`, `r`, `s`, `e`;
4. `c = c*`, the old-key **string** equals `K*`, `r = r*`, and, if `N` is given,
   `e > N`;
5. `V_old(K, M(b), σ_old)`;
6. `V_new(P, M(b), σ_new)`.

A receipt is **valid for `E`** when `Check(R, E)` accepts. The old-key string
decoding (step 3) accepts a string only if it is 40 to 60 characters of the XRPL
base58 alphabet, decodes to 38 bytes `y` with `y[0] = 28` and
`y[34..38] = SHA-256(SHA-256(y[0..34]))[0..4]`, and `K = y[1..34]` is a valid
point: not a weak Ed25519 key, or a valid compressed secp256k1 point.

**D9 (signed sets).** For an honest old key `K`, `Q_old(K)` is the set of all
byte strings `X` on which the holder of `K` has produced an old-scheme signature,
by any tool, for any purpose, at any time. For an honest new key `P`,
`Q_new(P)` is the set of all pairs `(ctx, X)` on which the holder of `P` has
produced an ML-DSA-65 signature. In the model these are exactly the oracle
queries for that key.

**D10 (admission scope and consumer rule).** An admission scope is the pair
`S = (c*, r*)` pinned by the consumer (never chosen by an uploader). Let `V` be
the finite set of receipts the consumer holds that are valid for
`(c*, K, r*, N)` for some `K` on its pinned list. For each old key `K` let

```text
Map(K) = { (b.P, b.a) : R ∈ V, R has body b, b.K = K }.
```

The consumer rule assigns each `K` exactly one state:

- `NONE(K)` if `Map(K)` is empty;
- `HOLD(K)` if `|Map(K)| ≥ 2`, or if `Map(K) = {(P, a)}` and some other old key
  `K' ≠ K` has a pair `(P, a')` in `Map(K')` (two old keys bind one new key);
- `ADMIT(K, P, a)` otherwise, that is, `Map(K) = {(P, a)}` and no other old key
  binds `P`.

`Seat(K) = 1` and `BackPay(K) = 1` if `ADMIT`, else 0. "Seat" here means
eligibility for at most one seat on receipt grounds; the score, follower-node
and two-seats-per-owner rules of the transition plan are separate. "BackPay"
means one back-pay entitlement record for the key; the months and amounts, and
the grouping of keys into operators, are computed elsewhere. A key on `HOLD`
waits for a manual step outside this paper; there is no first-wins or
last-write-wins rule.

**D11 (the game).** The challenger generates `n_old` honest old key pairs (the
attacker chooses which use Ed25519, `n_Ed`, and which secp256k1, `n_secp`) and
`n_new` honest ML-DSA-65 key pairs, and gives the attacker all public keys. The
attacker has two oracles: `O_old(K, X)` returns an old-scheme signature on `X`
under honest `K` and adds `X` to `Q_old(K)`; `O_new(P, ctx, X)` returns an
ML-DSA-65 signature on `(ctx, X)` under honest `P` and adds `(ctx, X)` to
`Q_new(P)`. When a query to `O_old` is a string beginning with the receipt
prefix, or a query to `O_new` has context `ctx*`, the attacker also hands the
challenger a body `b_X` with `M(b_X) = X`, and the challenger records it. The
challenger checks that the supplied body passes D8 step 3 and that
`M(b_X) = X`. Availability of this body is an explicit witness requirement of
this game. It is satisfied when the body used to prepare the message is
supplied with the query; it does not follow merely from signing
receipt-prefixed text, from A8, or from collision resistance. The collision
reductions below use these recorded witnesses. The attacker outputs a finite list of
receipts and expectations; "the attacker outputs `R` with property X" means
that some receipt in the list has X. Everything a consumer receives is treated
as attacker output: the attacker sees every honest receipt and decides what the
consumer gets. Honest keys are
assumed pairwise distinct (a repeat happens only with negligible probability
under honest key generation); that probability is left out of every bound
below.

```mermaid
sequenceDiagram
    autonumber
    actor Op as Operator
    participant New as New machine, postfiat-node
    participant Old as Old machine, validator-keys
    participant Con as Consumer
    Op->>New: body.json, public fields only
    New-->>Op: M on stdout, readable summary on stderr
    Note over Op: compare chain, round, account and<br/>new-key fingerprint with own inputs
    Op->>Old: validator-keys sign 'M'
    Old-->>Op: σ_old, signature on M by old master key K
    Op->>New: σ_old, public
    Note over New: verify σ_old on M first,<br/>then sign M with new key P<br/>under the receipt context ctx*
    New-->>Op: receipt.json = body, σ_old, σ_new
    Op->>Con: receipt.json
    Note over Con: Check with its own chain c*, round r*,<br/>old key K and deadline time N, then the rule:<br/>once per old key, conflicts held
```

*Figure 1. Who signs what, and when. The old key signs on the old machine
with the standard tool; only the public signature travels. Both signatures
cover the same `M`. The consumer never takes its expected values from the
receipt. `σ_old` is the old-key signature; `ctx*` is the receipt's fixed ML-DSA
context string (A10).*

```mermaid
flowchart LR
    F["Signed fields b:<br/>version, old key K, new key P,<br/>chain c, round r, deadline hash h,<br/>deadline seq s, expiry e"] --> B["B: canonical CBOR map (D2),<br/>keys 1 to 8"]
    B --> H["H = SHA-256 of<br/>00 18, label, B"]
    H --> C["C: CBOR array<br/>H, account a, date t"]
    A["Account a, date t"] --> C
    C --> M["M = L1V2_IDENTITY_RECEIPT_V1:<br/>followed by hex of C"]
    M --> SO["Old key signs M:<br/>Ed25519 on M, or ECDSA on SHA512Half of M"]
    M --> SN["New key signs M:<br/>ML-DSA-65 with context ctx*"]
    M --> ID["receipt_id = SHA-256 of M"]
```

*Figure 2. How the signed message is built. Eight fields go through `B` and
`H`; the account and date join in `C`. Everything either signature covers
reaches it through `M`. CBOR is the binary encoding of D2 and D4;
`SHA512Half` is the first 32 bytes of SHA-512; `ctx*` is the receipt's fixed
ML-DSA context string.*

```mermaid
flowchart TD
    S0["receipt bytes and the consumer's c*, K*, r*, N"] --> S1{"32 KiB or less?"}
    S1 -- no --> R1["receipt_too_large"]
    S1 -- yes --> S2{"closed JSON: no unknown or duplicate<br/>fields, no floats, no trailing data?"}
    S2 -- no --> R2["invalid_receipt_json"]
    S2 -- yes --> S3{"schema is v1?"}
    S3 -- no --> R3["wrong_schema"]
    S3 -- yes --> S4{"domain constant?"}
    S4 -- no --> R4["wrong_domain"]
    S4 -- yes --> S5{"version 1?"}
    S5 -- no --> R5["unknown_version"]
    S5 -- yes --> S6{"account characters and length?"}
    S6 -- no --> R6["invalid_tasknode_account"]
    S6 -- yes --> S7{"real calendar date?"}
    S7 -- no --> R7["invalid_issued_at"]
    S7 -- yes --> S8{"old key: base58check, token 28,<br/>valid point, not weak?"}
    S8 -- no --> R8["invalid_old_master_key"]
    S8 -- yes --> S9{"new key: 3904 lowercase hex?"}
    S9 -- no --> R9["invalid_new_public_key"]
    S9 -- yes --> S10{"deadline hash: 64 lowercase hex?"}
    S10 -- no --> R10["invalid_deadline_hash"]
    S10 -- yes --> S11{"chain, round, sequence, expiry<br/>within registry ranges?"}
    S11 -- no --> R11["invalid_chain_id, invalid_genesis_round_id,<br/>invalid_ledger_seq or invalid_expiry"]
    S11 -- yes --> S12{"chain equals c*?"}
    S12 -- no --> R12["chain_id_mismatch"]
    S12 -- yes --> S13{"old key string equals K*?"}
    S13 -- no --> R13["old_master_key_mismatch"]
    S13 -- yes --> S14{"round equals r*?"}
    S14 -- no --> R14["genesis_round_id_mismatch"]
    S14 -- yes --> S15{"no N given, or expiry above N?"}
    S15 -- no --> R15["receipt_expired"]
    S15 -- yes --> S16{"old signature valid on M?"}
    S16 -- no --> R16["invalid_old_signature"]
    S16 -- yes --> S17{"new signature 3309 bytes and<br/>valid on M with ctx*?"}
    S17 -- no --> R17["invalid_new_signature"]
    S17 -- yes --> OK["accepted: report with every signed field,<br/>receipt_id and identity_receipt_digest"]
```

*Figure 3. The check's decision flow (D8), in the order of `check_json` and
`check` in `validator_receipt.rs`. Every refusal has a name and stops the check.
The cheap comparisons with the consumer's own values come before any signature
work; the old signature is checked before the new one.*

## 4. Claims

Lemmas L1 to L7 are tools. Claims T1 to T6 are the results. Every probability
is over the game of D11. `τ` and `q` are the attacker's running time and number
of queries. Let `ℓ` be the number of output pairs. In each bound, `τ'`
upper-bounds the full reduction time: the attacker's time, generation of the
other keys, local answers to all non-challenge signing queries, validation and
storage of required witnesses, and checking and searching all `ℓ` output pairs
and relevant query records. The reduction forwards at most `q` queries to its
challenge oracle. All collision-finder bounds (`ε_CR`) likewise include their
complete simulation and search time. Scanning the entire output list requires
time but no additional output-index guessing factor in the success
probability. Bounds written without arguments, as in T4 to T6, mean
`ε_Ed(τ', q)`, `ε_secp(τ', q)`, `ε_ML(τ', q)` and `ε_CR(τ')`.

- **L1 (hex).** On strings of exactly `2k` characters from `0-9a-f`, lowercase
  hex decoding is a bijection onto `k`-byte strings.
- **L2 (base58 key strings are canonical).** Two old-key strings accepted by
  D8 step 3 that decode to the same 33-byte key are the same string.
- **L3 (the CBOR writer is prefix-free and injective).** For each of the three
  item kinds the writer emits (unsigned integer, byte string, text string), the
  encoding is injective and no encoding is a proper prefix of another. Hence a
  concatenation of such encodings, in a fixed order of fixed kinds, determines
  each item.
- **L4 (equal `M` exhibits a collision).** If `b ≠ b'` are bodies that pass D8 step 3
  and `M(b) = M(b')`, then `00 18 || L || B(b)` and `00 18 || L || B(b')` are
  two different strings with the same SHA-256 digest.
- **L5 (prefix disjointness).** For every body `b`, `M(b)` differs from every
  message of the forms listed in A9 (ii) to (v).
- **L6 (context encoding).** The FIPS 204 map
  `(ctx, X) ↦ 00 || byte(|ctx|) || ctx || X` is injective on pairs with
  `|ctx| ≤ 255`.
- **L7 (strict secp256k1 verification is stricter).** If the strict old-key
  check (D6, secp256k1 case) accepts `σ` on `X` under `K`, then standard ECDSA
  verification accepts the parsed `(r_σ, s_σ)` on `SHA512Half(X)` under `K`.

**T1 (old-key binding).** For every attacker,

```text
Pr[ the attacker outputs R, E with Check(R, E) = accept, body b,
    b.K = K for an honest K, and M(b) ∉ Q_old(K) ]
  ≤ n_Ed · ε_Ed(τ', q) + n_secp · ε_secp(τ', q).
```

In words: except with the probability of forging an old-key signature, no
attacker produces a valid receipt for an honest old key whose holder did not
sign exactly that `M`.

**T2 (no cross-protocol reuse of old signatures).** Split `Q_old(K)` into the
messages of the forms A9 (ii) to (v), call them `Q_other(K)`, and the rest.
Then, except with the probability of T1, every valid receipt for honest `K` has
`M(b) ∈ Q_old(K) \ Q_other(K)`: its `M` was signed through `validator-keys
sign` as text beginning with the receipt prefix, which by A8 means it was signed
as a receipt. Other-protocol signatures alone cannot authorize a receipt whose
exact `M` the old-key holder never signed, except with T1's probability. If the
holder also signed `M`, this theorem establishes message authorization, not
which signing call produced a particular accepted signature byte string.

**T3 (new-key binding).** For every attacker,

```text
Pr[ the attacker outputs R, E with Check(R, E) = accept, body b,
    b.P = P for an honest P, and (ctx*, M(b)) ∉ Q_new(P) ]
  ≤ n_new · ε_ML(τ', q).
```

Moreover (T3b), a signature that the holder of `P` made under any other context
(consensus proposal or vote, transport authentication, transactions, the empty
context) is not a valid new half for any `M(b)`, unless the holder also signed
`(ctx*, M(b))`, except with the probability bound above.

**T4 (chain, round and expiry binding).** (a) Let `K` be honest and fix
`(c, r)`. Let `G_a`, the hypothesis of (a), be the event that every message `X`
in `Q_old(K)` that begins with the receipt prefix equals `M(b_X)` for its body
`b_X` (recorded by D11) and that body has chain `c` and round `r`. Then for
every `(c', r') ≠ (c, r)` and every `N`,

```text
Pr[ G_a holds and the attacker outputs R with Check(R, (c', K, r', N)) = accept ]
  ≤ n_Ed · ε_Ed + n_secp · ε_secp + ε_CR.
```

This bounds the joint event, not a probability conditioned on `G_a`. For an
attacker that makes `G_a` hold in every run, it bounds the probability of
acceptance. T6(d) is stated the same way.

(b) If `Check(R, (c*, K*, r*, N))` accepts with `N` given, then the expiry `e`
in the body satisfies `e > N`. If moreover `K` is honest, then, except with
probability `n_Ed · ε_Ed + n_secp · ε_secp + ε_CR` (T1 and L4), the holder of
`K` signed a receipt message whose body is exactly `b`, so `e` is an expiry
that holder signed.

In T4 an honest key `K` used as an expected value stands for its canonical
string; by L2 that string is unique.

**T5 (tamper evidence).** Let `R` be a receipt, valid for some expectation,
with body `b` whose old key `K` and new key `P` are honest. Let `R'` be any
receipt with body `b' ≠ b` (as values, D1) that is valid for some expectation.
Then, except with probability
`n_Ed · ε_Ed + n_secp · ε_secp + n_new · ε_ML + ε_CR`:

1. `M(b') ≠ M(b)`;
2. if `b'.K = K`, then `M(b') ∈ Q_old(K)`: the holder of `K` signed the changed
   statement itself;
3. if `b'.P = P`, then `(ctx*, M(b')) ∈ Q_new(P)`.

In particular, if neither original holder signed any other receipt message, an
accepted receipt with a different body cannot retain either original key,
except with the stated probability. This is a retained-key authentication
guarantee. It makes no universal claim about reusing particular signature bytes
under attacker-chosen replacement keys.

**T6 (the consumer rule).** For every finite set `V` of receipts:

- (a) every old key `K` has `Seat(K) ≤ 1` and `BackPay(K) ≤ 1`, and the totals
  are at most the number of distinct old keys in `V`;
- (b) the outcome depends only on the set of triples `(b.K, b.P, b.a)` in `V`,
  not on arrival order, copies, dates, deadline or expiry fields, JSON
  formatting or signature encodings;
- (c) no new key `P` is admitted for two different old keys;
- (d) let an honest operator hold `K` and `P`, and fix an account `a`. Let
  `G_d`, the hypothesis of (d), be the event that the only messages beginning
  with the receipt prefix that `K` signed, and the only messages that `P`
  signed under `ctx*`, are `M(b_1), ..., M(b_m)`, for bodies (recorded by D11)
  with old key `K`, new key `P`, account `a` and scope `(c*, r*)`. Then
  `Pr[ G_d holds, V contains a receipt with one of the bodies b_1, ..., b_m,
  and the rule does not give ADMIT(K, P, a) ] ≤ n_Ed · ε_Ed +
  n_secp · ε_secp + n_new · ε_ML + ε_CR`. So, while `G_d` holds and `V`
  contains one of its receipts, no attacker can put this operator on hold or
  change its mapping, except in an event of at most that probability, provided
  the consumer checks both halves. As in T4(a), this bounds a joint event, not a conditional
  probability.

### What is not claimed

These are limits of the design, and one limit of the proofs: a receipt
message signed without its body (end of the first bullet; Section 8).

- **A message signed blindly.** T1 and T3 say the key holders *signed* `M`. If
  an operator signs an `M` that a helper supplied, and that `M` names the
  helper's new key and account, the result is a fully valid receipt; nothing in
  T1 to T5 prevents it, because the operator's signature was obtained through
  the oracle. `M` is not readable by a person (it is hex of a hash). The
  specification's mitigation: sign only an `M` you printed yourself from your
  own body file, and compare the readable stderr summary (chain, round, account,
  first 16 hex digits of SHA-256 of the new key) with your own inputs. If the
  operator also signs its own receipt and the consumer receives both, T6 turns
  the conflict into `HOLD`, so the helper is not paid; if the operator signs
  only the helper's message, the helper wins. If the helper hands over only a
  receipt-prefixed text and no body, that query lies outside the game of D11
  (Section 2.1), and T4 and T6(d) say nothing about it; that is a limit of the
  proofs, listed in Section 8.
- **Key compromise.** If an old master key's secret leaks, A11 fails for that
  key and the thief can make receipts. If the true operator also signs, T6
  gives `HOLD`; otherwise the thief is admitted.
- **Revocation.** A second receipt does not revoke the first. The check does not
  establish that a key is registered, unrevoked or still held by the historical
  operator, or that the receipt was submitted before the deadline. Those facts
  belong to the consumer's pinned history.
- **The deadline ledger.** The check never compares the deadline ledger hash
  `h` and sequence `s` a receipt names with anything the consumer holds. A
  receipt with the right chain, round and old key and an expiry above `N` is
  accepted whatever ledger it names. Tying a receipt to the consumer's real
  deadline ledger needs checks outside D8 (Section 5.5).
- **Same person.** A receipt shows that the holder of `K` and the holder of `P`
  each signed `M`. It does not show that they are one person, nor anyone's legal
  identity. Two cooperating people can make a receipt.
- **The hot-key choice.** The new key is the new chain's hot validator key, as in
  the genesis body. After a hot-key rotation the receipt still names the old hot
  key; carrying the link forward is the registry's continuity receipt, outside
  this paper.
- **The account.** A nonempty account is signed context, not proof of access to
  that Task Node account. An empty account binds the keys only and never chooses
  a payout; a consumer must not pay whoever uploads a public receipt.
- **Per-operator grouping, scores, follower health.** T6 counts per old key.
  Grouping keys into operators (one Task Node account, a shared verified domain)
  and the other seat rules are not covered.

## 5. Proofs

### 5.1 Lemmas

**Proof of L1.** Each byte `x` maps to the two characters for `⌊x/16⌋` and
`x mod 16`, each from the 16 characters `0-9a-f`, and each character stands for
exactly one value in 0 to 15. So a string of `2k` such characters splits into
`k` pairs, each pair names exactly one byte, and different byte strings give
different character strings. The map is therefore a bijection between `k`-byte
strings and `2k`-character strings over `0-9a-f`. Uppercase characters are not
in this set; D8 step 3 refuses them for `P` and `h` (`canonical_hex`). ∎

**Proof of L2.** Let `str` be a string accepted by D8 step 3 and `y` its 38-byte
decoding. Base58 decoding (A7) reads `str` as a base-58 numeral `n` over the
XRPL alphabet, writes `n` as minimal big-endian bytes, and prepends one zero
byte for each leading zero digit (the character `r` in this alphabet). Because
`y[0] = 28 ≠ 0`, `str` has no leading `r`, so `str` is the base-58 numeral of
`n = int(y)` with no leading zero digit. Every positive integer has exactly one
such numeral (uniqueness of positional notation), so `str` is a function of `y`.
Next, `y = 28 || K || ck(K)` where `ck(K)` is the first 4 bytes of
`SHA-256(SHA-256(28 || K))`, a function of `K`; so `y` is a function of `K`.
Composing, `str` is a function of `K`: two accepted strings with the same key
`K` are equal. ∎

Consequence used below: D8 step 4 compares strings, and by L2 string equality
and key equality coincide on accepted strings. An expected string `K*` that is
not canonical matches no accepted string, which only causes refusals.

**Proof of L3.** Each item is `head(m, arg) || content`, where `m` is the major
type (0 for integers, 2 for byte strings, 3 for text) and, for strings, `arg`
is the content length. The first byte holds `m` in its top three bits and the
"additional information" `ai` in its low five bits. If `ai < 24` the head is
this one byte and `arg = ai`; if `ai` is 24, 25, 26 or 27 the head continues
with 1, 2, 4 or 8 bytes holding `arg`. The writer emits no other `ai`.

*Prefix-free.* Suppose `enc(x)` is a prefix of `enc(y)`. They share the first
byte, so they have the same `m` and the same head width. They therefore share
the whole head, so the same `arg`. For integers the item is the head alone; for
strings the total length is head width plus `arg`. Either way the two encodings
have the same length, and a prefix of equal length is the whole string:
`enc(x) = enc(y)`.

*Injective.* If `enc(x) = enc(y)`, they have the same `m` (same kind), the same
`arg`, and for strings the same content bytes. An integer is its `arg`; a byte
string is its content; a text string is its UTF-8 content. So `x = y`.

*Concatenations.* Let `E(x_1, ..., x_k) = enc(x_1) || ... || enc(x_k)` with the
kinds fixed by position, and suppose `E(x) = E(y)`. Both strings start with
`enc(x_1)` and `enc(y_1)`, so one is a prefix of the other; by prefix-freeness
they are equal, and by injectivity `x_1 = y_1`. Removing that common prefix and
repeating `k` times gives `x_i = y_i` for all `i`. The fixed bytes in `B` and
`C` (the map and array heads `A8` and `83`, and the map keys `01` to `08`) are
the same in both strings and are removed the same way. ∎

L3 does not need the shortest-form rule: it holds for the writer's own outputs.
Shortest form matters only so that an independent port emits the same bytes,
which is an interoperability fact checked by the vectors, not a security
property used here.

**Proof of L4.** Let `b ≠ b'` both pass D8 step 3 with `M(b) = M(b')`.

1. Both strings start with the same 25-byte prefix (D5), so
   `hex(C(b)) = hex(C(b'))`. By L1, `C(b) = C(b')`.
2. `C` is `83` followed by the encodings of a byte string, a text string and
   a text string (D4). By L3, `H(b) = H(b')`, `a = a'` and `t = t'`.
3. Suppose `B(b) ≠ B(b')`. Then `00 18 || L || B(b)` and
   `00 18 || L || B(b')` are different strings (same prefix, different rest)
   with the same SHA-256 digest `H(b) = H(b')`. That is the collision the lemma
   names.
4. Otherwise `B(b) = B(b')`. `B` is `A8` followed by the keys `01` to `08`
   and the encodings of `v, K, P, c, r, h, s, e`, of fixed kinds (D2). By L3
   these eight values are equal.
5. With step 2, all ten signed values are equal, so `b = b'`, a contradiction.
   Hence step 3 must hold. ∎

**Proof of L5.** Write `M = M(b)`. From D5: `M[0] = 'L' = 0x4C`,
`M[3] = '2' = 0x32`, and `|M| ≥ 119`.

- (ii) An XRPL hash prefix is four bytes: three uppercase ASCII letters and a
  zero byte. In `postfiatd` at `0085a1ff8`, `include/xrpl/protocol/HashPrefix.h`
  defines all 13 prefixes as `make_hash_prefix(a, b, c) = (a << 24) +
  (b << 16) + (c << 8)`, and `src/libxrpl/protocol/Sign.cpp` writes the prefix
  first, most significant byte first (`add32`). Examples are `STX\0`, `SMT\0`,
  `VAL\0`, `PRP\0`, `MAN\0`, `CLM\0`, and the ledger-header prefix `LWR\0`,
  which also begins with `L`. Any framed message `X` has
  `X[3] = 0x00 ≠ 0x32 = M[3]`.
- (iii) A domain attestation begins with `[domain-attestation-blob:`, so
  `X[0] = '[' = 0x5B ≠ 0x4C`.
- (iv) A Task Node challenge begins with `pf-tasknode:`, so
  `X[0] = 'p' = 0x70 ≠ 0x4C`.
- (v) The earlier `fork_message` is a 32-byte digest, and `32 ≠ |M| ≥ 119`.

In each case `X ≠ M`. ∎

**Proof of L6.** Given `Y = 00 || byte(|ctx|) || ctx || X`, the second byte of
`Y` is `|ctx|`, the next `|ctx|` bytes are `ctx`, and the rest is `X`. So `Y`
determines `(ctx, X)`, and different pairs give different `Y`. The one-byte
length field requires `|ctx| ≤ 255`; `|ctx*| = 43`. ∎

**Proof of L7.** The strict check parses `σ` with `from_der` into `(r_σ, s_σ)`,
refuses if `normalize_s` would change `s_σ` (that is, if `s_σ > n/2`), and then
calls ECDSA prehash verification of `(r_σ, s_σ)` on `SHA512Half(X)` under `K`
(`verify_old` in `validator_receipt.rs`, under A6 and A7). Acceptance therefore
includes acceptance by standard verification of the same `(r_σ, s_σ)`; the extra
conditions only remove signatures. ∎

### 5.2 Proof of T1 (old-key binding)

Let `W` be the event in T1, and `W_i` the event that some output receipt is
accepted with `b.K = K_i` for honest key `K_i` and `M(b) ∉ Q_old(K_i)`. Every
outcome in `W` lies in some `W_i`, so `Pr[W] ≤ Σ_i Pr[W_i]` (union bound).

Fix the scheme `Π ∈ {Ed25519, secp256k1}` and let `I_Π` be the `n_Π` honest
keys of that scheme. Build an adversary `B_Π` against EUF-CMA of `Π` (A1 if
`Π` is Ed25519, A2 if secp256k1):

1. `B_Π` receives a challenge public key `pk*` and a signing oracle `Sign*`.
2. It picks `j` uniformly from `I_Π`, sets `K_j` to `pk*` (encoded as
   `0xED || pk*`, or as the compressed point), and generates every other old and
   new key pair itself, honestly.
3. It runs the attacker. It answers `O_old(K_j, X)` with `Sign*(X)`, and every
   other oracle query with the secret keys it generated. The attacker's view has
   the same distribution as in the game: keys come from the same generator, and
   signatures from the same signing algorithm. For secp256k1 keys, A9 says that
   digest-path signatures are `Sign(sk, X)` for a message `X`, so every
   signature the real key could produce is an oracle answer.
4. When the attacker outputs its list, `B_Π` runs `Check(R, E)` on each pair
   itself (Check uses public data only). For the first one that is accepted
   with `b.K = K_j` and `M(b) ∉ Q_old(K_j)`, `B_Π` outputs the forgery
   `(M(b), σ_old)`.

*The output is a valid forgery.* Check accepted, so step 5 of D8 accepted:
`V_old(K_j, M(b), σ_old) = 1`, with `K_j` the decoded body key (D8 step 3).
For Ed25519 this is the verification of A1 (under A6, A7). For secp256k1, L7
gives standard verification of the parsed signature on `SHA512Half(M(b))`,
which is the verification of A2. The message `M(b)` is not in `Q_old(K_j)`,
which is exactly the set of messages `B_Π` sent to `Sign*`. So it is fresh.

*Probability.* The simulated game has the same distribution as the real one,
and `j` is chosen independently of the attacker's view, so for each `i`,
`Pr[W_i and j = i] = Pr[W_i] / n_Π`. `B_Π` wins at least when `W_j` happens, so
`Pr[B_Π wins] ≥ Σ_{i ∈ I_Π} Pr[W_i and j = i] = (1/n_Π) · Σ_{i ∈ I_Π} Pr[W_i]`.
Since `Pr[B_Π wins] ≤ ε_Π(τ', q)`, we get
`Σ_{i ∈ I_Π} Pr[W_i] ≤ n_Π · ε_Π(τ', q)`, where `τ'` is the full reduction time
of Section 4: it includes generating the other keys, answering every
non-challenge query locally, keeping the query records, and running Check on
all `ℓ` output pairs, not one. If `n_Π = 0`, `I_Π` is empty, no guessing
reduction is run for that scheme, and its sum is zero. Summing
over the two schemes and using the union bound above:
`Pr[W] ≤ n_Ed · ε_Ed + n_secp · ε_secp`. ∎

*Remark (key substitution).* For some signature schemes, given a signature on
`X` under `K`, one can construct a different key `K'` under which the same
signature verifies on `X`. Binding the public key into `M` prevents relabelling
a receipt with a different key while keeping the same signed message, unless
SHA-256 collides (L4: a body naming `K'` and a body naming `K` with the same
`M` exhibit a collision). T1 protects a fixed honest old key, and T5 states the
corresponding retained-key guarantees. These arguments do not by themselves
prove general signature robustness under attacker-chosen replacement keys.

### 5.3 Proof of T2 (no cross-protocol reuse)

Let `R` be valid for some `E` with body `b` and honest old key `K`.

1. By T1, except with the probability stated there, `M(b) ∈ Q_old(K)`.
2. By A9, every element of `Q_old(K)` is either text signed through
   `validator-keys sign` (form i) or a message of the forms (ii) to (v), which
   make up `Q_other(K)`.
3. By L5, `M(b)` is not of any of the forms (ii) to (v), so
   `M(b) ∉ Q_other(K)`.
4. Therefore `M(b) ∈ Q_old(K) \ Q_other(K)`: it is text the holder signed through
   `validator-keys sign`, and it begins with `L1V2_IDENTITY_RECEIPT_V1:`. By A8
   the holder signed it as a receipt.

For the secp256k1 digest path the same argument applies through A9: a digest
signature over `SHA512Half(X)` with `X` framed by a hash prefix is `Sign(sk, X)`
with `X ∈ Q_other(K)`. L5 excludes `X = M(b)`. If a signature obtained for `X`
also verifies on `M(b)` and `M(b) ∉ Q_old(K)`, it is a fresh-message forgery
bounded by T1. If `M(b)` was also queried, T1 makes no signature-provenance
claim; the valid receipt is already authorized at the message level. (L5 is a
statement about messages; it does not by itself make the two SHA512Half digests
differ.) ∎

The argument depends on the list in A9 being complete. A signing use of old
master keys that is missing from that list, and that can produce text beginning
with the receipt prefix, would break T2; Section 8 records this.

### 5.4 Proof of T3 (new-key binding)

Identical in structure to T1, with ML-DSA-65 and A3.

1. An adversary `B_ML` against A3 receives `pk*` and an oracle `Sign*(ctx, X)`,
   picks `j` uniformly from the `n_new` honest new keys, sets `P_j = pk*`, and
   generates all other keys itself.
2. It answers `O_new(P_j, ctx, X)` with `Sign*(ctx, X)` and other queries itself.
   The view is distributed as in the game.
3. When the attacker outputs its list, run `Check` on each `(R, E)`. For the
   first accepted pair with `b.P = P_j` and `(ctx*, M(b)) ∉ Q_new(P_j)`, output
   `(ctx*, M(b), σ_new)`. If none exists, fail.

Check accepted, so D8 step 6 accepted: `ML-DSA.Verify(P_j, M(b), σ_new, ctx*)`
holds (under A6, A7), which is verification of the pair `(ctx*, M(b))` in A3.
The pair was never queried, so the output is a valid forgery. The guess of `j`
costs a factor `n_new`, as in T1: `Pr ≤ n_new · ε_ML(τ', q)`, with `τ'` the
full reduction time of Section 4, including the scan of all `ℓ` output pairs.
If `n_new = 0` the event is empty and the bound is zero.

*T3b.* Let `σ` be a signature that the holder of `P` made on `(ctx', X)` with
`ctx' ≠ ctx*`. For `σ` to be a valid new half of a receipt with body `b`, Check
requires `ML-DSA.Verify(P, M(b), σ, ctx*)`. By L6, `(ctx*, M(b)) ≠ (ctx', X)`
as pairs and as FIPS 204 internal messages. So, unless `(ctx*, M(b))` is itself
in `Q_new(P)`, this is a forgery on a fresh pair, bounded by the first part.
This fresh-pair statement holds under A3 whichever application made the
queries. A10 adds only a gloss on provenance: if it holds, every `ctx*` pair in
`Q_new(P)` is a receipt message that the maker signed. ∎

### 5.5 Proof of T4 (chain, round and expiry binding)

(a) Suppose `Check(R, (c', K, r', N))` accepts with body `b`.

1. D8 step 4 compared strings exactly, so `b.c = c'` and `b.r = r'`. It also
   compared the old-key string with `K`; equal strings decode to the same
   key, so `b.K = K` as bytes.
2. By T1, except with probability `n_Ed · ε_Ed + n_secp · ε_secp`,
   `M(b) ∈ Q_old(K)`.
3. `M(b)` begins with the receipt prefix (D5). By the hypothesis of T4(a),
   `M(b) = M(b_X)` for some body `b_X` with `b_X.c = c` and `b_X.r = r`.
4. By L4, either `b = b_X` or there is a SHA-256 collision. A reduction that
   runs the game knows `b_X` (recorded with the query, D11) and receives `b`
   from the attacker's receipt, so it can output the two preimages; the second
   case therefore has probability at most `ε_CR`.
5. If `b = b_X`, then `c' = b.c = c` and `r' = b.r = r`, contradicting
   `(c', r') ≠ (c, r)`.

So acceptance happens only in the failure events of steps 2 and 4, whose
probabilities add to the bound. ∎

(b) D8 step 4 refuses `e ≤ N` (`receipt_expired`). If Check accepts, `e > N`.
If `K` is honest, T1 gives `M(b) ∈ Q_old(K)` except with its probability: the
holder signed the string `M(b)`. In the game of D11 that query carries a
recorded body `b_X` with `M(b_X) = M(b)`, and `b_X = b` by L4 unless SHA-256
collides (the reduction holds `b_X` and receives `b`). So the holder signed a
statement with this `e`. This attribution step needs the recorded body; for a
receipt-prefixed text signed without one, only `e > N` and T1's message-level
statement remain. ∎

T4 authenticates the signed values `h`, `s` and `e`, and, when `N` is
supplied, establishes `e > N`. It does not establish that `(h, s)` names a
finalized ledger or that `N` is that ledger's close time. A12's correct pinned
`N` alone does not establish either fact, because D8 does not compare `h` or
`s` with consumer expectations. A consumer requiring this association must
independently pin the deadline ledger hash, sequence and close time, check the
receipt's hash and sequence against them, and establish any required inclusion
by the deadline. Those checks are outside D8 and this theorem.

### 5.6 Proof of T5 (tamper evidence)

Let `R` have body `b` with honest `K` and `P`, and let `R'` with body `b' ≠ b`
be valid for some expectation.

1. *Item 1.* If `M(b') = M(b)`, then by L4 (both bodies pass D8 step 3,
   because `R` and `R'` are both valid for some expectation)
   there is a SHA-256 collision, probability at most `ε_CR` (the reduction knows
   `b` and receives `b'`).
2. *Item 2.* If `b'.K = K`, T1 applied to `R'` gives `M(b') ∈ Q_old(K)`, except
   with probability `n_Ed · ε_Ed + n_secp · ε_secp`.
3. *Item 3.* If `b'.P = P`, T3 applied to `R'` gives `(ctx*, M(b')) ∈ Q_new(P)`,
   except with probability `n_new · ε_ML`.

By the union bound, all three hold except with the sum of the probabilities.
For the final sentence: if the only receipt message in `Q_old(K)` is `M(b)` and
the only `ctx*` pair in `Q_new(P)` is `(ctx*, M(b))`, then item 2 with item 1
rules out `b'.K = K` (it would need `M(b') = M(b)`), and item 3 with item 1 rules
out `b'.P = P`. ∎

What a change to each part of the receipt does:

| Change | Result | Why |
| --- | --- | --- |
| `schema` or `domain` | refused | constants (D8 steps 2 and 3) |
| any of the ten signed fields | accepted only if the holder of each honest key it names signed the new `M` | T1 and T3; T5 for an original key that is kept |
| the old key, keeping the new key | refused unless the new key's holder signed the new `M` | T5 item 3 |
| JSON whitespace, key order, escapes | same body, same `M`, same `receipt_id` | D1 |
| signature encoding (hex case) or a second valid signature on the same `M` | same statement | signatures are not signed fields and are outside `receipt_id` |

The rows that cite T1, T3 or T5 hold except with the forgery or collision
probability of T5; the other rows are exact.

### 5.7 Proof of T6 (the consumer rule)

(a) The three conditions in D10 are mutually exclusive and exhaustive: `NONE`
exactly when `Map(K)` is empty; when it is not empty, `HOLD` exactly when the
stated condition holds, and `ADMIT` exactly when it does not. So each `K` has
exactly one state, and `Seat(K)`, `BackPay(K)` are 1 only in `ADMIT`. Each is
therefore 0 or 1, and the sum over all keys is at most the number of distinct
keys `K` with nonempty `Map(K)`, which is the number of distinct old keys in `V`.
∎

(b) `Map(K)` is defined from the set of triples `(b.K, b.P, b.a)` over `R ∈ V`,
and the consumer rule is defined from the `Map` sets only. Adding a copy of a receipt, or a
receipt that differs only in `issued_at`, the deadline or expiry fields, JSON
formatting or signature bytes, adds a triple already present, so no `Map`
changes. Nothing in D10 refers to
order. ∎

(c) Suppose `ADMIT(K_1, P, a_1)` and `ADMIT(K_2, P, a_2)` with `K_1 ≠ K_2`.
Then `(P, a_2) ∈ Map(K_2)` with `K_2 ≠ K_1`, which is the second `HOLD`
condition for `K_1`. That contradicts `ADMIT(K_1, ...)`. ∎

(d) Receipt messages are as defined after D5. Let the honest operator hold
`K` and `P`, and
suppose the only receipt messages in `Q_old(K)`, and the only messages paired
with `ctx*` in `Q_new(P)`, are `M(b_1), ..., M(b_m)`, each with `b_i.K = K`,
`b_i.P = P`, `b_i.a = a` (the bodies are recorded, D11). Every receipt in `V`
is attacker output (D11).

1. Take any `R ∈ V` with `b.K = K`. By T1, `M(b) ∈ Q_old(K)`. It begins with the
   receipt prefix, so by hypothesis `M(b) = M(b_i)` for some `i`. By L4, `b = b_i`
   or SHA-256 collides. So `(b.P, b.a) = (P, a)`: `Map(K) ⊆ {(P, a)}`.
2. Take any `R ∈ V` with `b.P = P` and `b.K = K' ≠ K`. By T3,
   `(ctx*, M(b)) ∈ Q_new(P)`, so by hypothesis `M(b) = M(b_i)` for some `i`; by
   L4, `b = b_i`, so `b.K = K`, a contradiction. So no other key binds `P`.
3. If `V` holds one of the operator's receipts, `Map(K) = {(P, a)}`, and by step 2
   the second `HOLD` condition fails, so `ADMIT(K, P, a)`.

The failure events are those of T1, T3 and one collision, which add to the
stated bound. ∎

*Why the consumer must check both halves.* Step 2 used T3. A consumer that
verifies only the old half (as Task Node's `validator-identity.js` did when
inspected on 30 November 2026) loses it, and (d) fails by construction: an
attacker with its own old key `K_A`, on the consumer's pinned list, signs a body
naming `K_A` and the victim's new key `P`, the old half verifies, and the consumer sees two old keys binding
`P` and holds the victim. The same consumer also cannot tell whether the named
new key is held by anyone.

```mermaid
flowchart TD
    V["All receipts the consumer holds that pass Check<br/>with its own c*, K, r* and N"] --> G["Group by old key K:<br/>Map(K) = set of new key and account pairs"]
    G --> E{"Map(K) empty?"}
    E -- yes --> NONE["NONE: no seat, no back pay"]
    E -- no --> T{"Two or more different pairs?"}
    T -- yes --> HOLD1["HOLD: conflict for this old key.<br/>No seat, no back pay until the manual step"]
    T -- no --> U{"Same new key P bound by<br/>another old key?"}
    U -- yes --> HOLD2["HOLD: both old keys.<br/>No seat, no back pay until the manual step"]
    U -- no --> ADMIT["ADMIT: at most one seat eligibility<br/>and one back-pay count for K"]
```

*Figure 4. The consumer rule of D10 for one old key. Copies and receipts that
differ only in date fall into the same pair and change nothing. There is no
first-wins branch: arrival order does not appear anywhere.*

## 6. How the claims fit together

T1 and T3 are the two halves. T2 and T3b say that other-protocol signatures do
not authorize an unqueried receipt message; they do not say which signing call
produced a particular signature once the holder has also signed `M`. Under A4,
L4 makes `M` computationally binding to all ten body values; L4 is a collision
extractor, not an unconditional inverse for `M`. T4 and T5 follow from T1, T3
and L4. T4(a), the attribution step of T4(b) and T6(d) also need the query
bodies that the game of D11 records. T6 adds the consumer's rule and uses T1,
T3 and L4 again for griefing resistance.

| Claim | Uses | Assumptions |
| --- | --- | --- |
| T1 | D6, D8, L7 | A1, A2, A6, A7, A9 (digest path), A11 |
| T2 | T1, L5 | as T1, plus A8, A9 |
| T3 | D7, D8 | A3, A6, A7, A11; T3b also L6 (A10 supports only the maker-provenance gloss, not the fresh-pair statement) |
| T4 | T1, L2, L4; D11: available query-body witnesses | as T1, plus A4 |
| T5 | T1, T3, L4 | as T1 and T3, plus A4 |
| T6 (a), (b), (c) | D10 only | none |
| T6 (d) | T1, T3, L4; D11: available query-body witnesses; its signing-history premise | as T1 and T3, plus A4 (A8 and A10 make the premise plausible; they do not replace it) |

A5 is used by no proof (it is a necessary condition of A2). A12 is used by no
proof; it decides whether a consumer's accepted receipts are the ones it meant
to accept. A12 does not cover the deadline ledger hash and sequence, which
Check never compares (Section 5.5).

## 7. Evidence

Everything in this section was **tested** or **read**. None of it is a proof.
The proof checks below are readings of the proofs by independent readers; none
of them is a machine check.

| Evidence | What it shows | What it does not show |
| --- | --- | --- |
| The 38 shared vectors on `main`, as regenerated by #359 (4 accepted, 34 refused: 14 `invalid_old_signature`, 4 `invalid_new_signature`, 3 `invalid_receipt_json`, 2 each `receipt_expired`, `invalid_old_master_key`, `invalid_tasknode_account`, and one each for 7 other reasons) | The implementation accepts four honest receipts (Ed25519, secp256k1, empty account, before deadline) and refuses each listed mutation, including high-S, trailing and non-minimal DER, duplicate JSON keys, an ML-DSA signature with the empty context, and an account change re-signed by the old key with a stale new signature. Run by `cargo test -p postfiat-node --lib validator_receipt --locked` and `scripts/test-validator-receipt-vectors.py`; the #352 author recorded 9 tests passed and 39 runner cases with no failure, on the vectors before #359. Not rerun for this paper. | That no other input is accepted. |
| Pull request #359, merged into `main` as `fce8e3f4` (30 November 2026) | Regenerated the vectors so that each refusal vector fails for its named rule only; before it, four vectors failed for two reasons (confirm read). The counts above are unchanged: the final read counted them on `main`, and so did this revision. | That a port enforces each rule: the regenerated vectors were not rerun for this paper. |
| Second read of #352 (independent reviewer) | Found no way to get a forged receipt accepted; traced that maker and checker share `signing_message`, that both signatures cover the same `M`, and that every body field reaches `H` or `C`. Its eight findings were fixed before merge. | No Rust build was run; ML-DSA was not verified independently. |
| Confirm read of the fix round | All eight findings closed; signed bytes unchanged. | Same limits. |
| Stdlib re-implementation by the reviewer (base58check, CBOR, SHA-256, reference Ed25519, secp256k1 ECDSA over SHA512Half with strict DER and low-S), written from the specification | Rebuilt `M` and `H` byte for byte for the 3 valid vectors before the fix round and the 4 after it; verified the old signatures; old-key results as expected for all 38 vectors. | ML-DSA. |
| A second stdlib rebuild made while drafting this paper | Rebuilt `M` and `H` for the 4 valid vectors before #359 and the 4 in #359 (now on `main`), 8 of 8 equal; `M` is 119 bytes for the empty account, matching D5's lower bound. The script is kept outside the repository. | Signatures. |
| Task Node `validator-identity.js` at `0c15d27`, as reported by the #352 author | Accepted the old-key half of the three valid vectors of that time, with its own base58 and signature code. | The new half, `H`, or any refusal rule. Task Node cannot check a whole receipt yet. |
| Independent proof check, round 1, of this paper at `f9676079e` (read, 30 November 2026) | Re-derived L1 to L7 and T1 to T6 from sketches written before the proof bodies (the lemma read saw the first sentences of the lemma proofs). Found no forged receipt; reported six points, P01 to P06, all corrected in `f2419e7fe`. Read `validator_receipt.rs` and `genesis_registry.rs` at `844d3edd2`, the locked `ecdsa`/`k256`/`der` sources, `validator-keys-tool` at `4c0fb75`, rippled 3.2.0 `HashPrefix.h` and `SecretKey.cpp`, Task Node's `validator-identity.js` at `0c15d27` and FIPS 204 Algorithms 2 and 3. | That its corrections are right (round 2 checked them). No Rust build, CLI run or `validator-keys` interoperability run. |
| The same check's independent probes (tested) | 38 of 38 vectors gave their expected outcome in an independent reference checker; for the 4 accepted vectors, `H` and `M` were rebuilt byte for byte and **both** halves verified (ML-DSA-65 with `dilithium-py` and the FIPS context); changing each of the 9 variable body fields changed `M`; an accepted vector was still accepted against an independently pinned deadline ledger sequence different from the one it names (P02); all 4,096 sets of triples over 3 old keys, 2 new keys and 2 accounts gave D10's properties. | Finite cases only. None of it proves L4, T6 or A6 and A7, and the deadline-ledger run concerns the independent checker; Rust's missing comparison was established by reading. |
| Independent proof check, round 2, of this paper at `f2419e7fe` (read, 1 December 2026), by a different reader who recorded its own proof sketches before reading the proofs | No findings: T1 to T6 hold as proven within the stated game and assumptions, and P01 to P06 are closed. Read `validator_receipt.rs`, `genesis_registry.rs`, the ML-DSA provider and `third_party/fips204`, the locked `ed25519-dalek`, `k256`, `ecdsa` and `der` sources, `validator-keys-tool` at `4c0fb75`, rippled 3.2.0 `HashPrefix.h`, `Sign.cpp` and `SecretKey.cpp`, and Task Node's challenge code at `0c15d27`. | No Rust build, CLI run, `validator-keys` binary run or machine check. It does not extend T4 or T6(d) to signing without a body. |
| The same round's probes (tested) | Re-ran the round-1 reference checker: 38 of 38 vectors, both halves of the 4 accepted, the 9 field mutations, the deadline-ledger countermodel and the 4,096 D10 sets. 10 new cases passed: signature hex case, JSON key order, whitespace and escapes, expiry equal to and just above `N`, a wrong pinned chain or round, chain and round relabelled together with the expectation, and a leading-zero base58 alias. | Finite cases only. |
| Final read of this paper at `f2419e7fe` against `main` at `6814cbc97` (read, 1 December 2026) | Re-derived L1 to L7 and T1 to T6(d); every step follows. Checked D1 to D8, every refusal name in Figure 3 and A10 against the code, and the vector counts and `M` lengths on `main`; read `postfiatd`'s `HashPrefix.h`, `SecretKey.cpp` and `RippledValidatorKeys.cmake`. Asked for seven corrections of status, stale facts and wording, made in this revision. | No Rust build or test run; the diagrams were not rendered. |
| Source reads for this revision (1 December 2026) | `postfiatd` at `0085a1ff8`: the 13 prefixes in `HashPrefix.h`, prefix-first framing in `Sign.cpp`, and `sign` in `SecretKey.cpp` (L5, A9). `validator-keys-tool` at `05742108`, the commit `postfiatd` builds: its `sign` and domain attestation differ from `4c0fb75` only by namespace renames. The Dynamic UNL sidecar's `commit.py` and `reveal.py` sign canonical JSON through `validator-keys sign` (A9). | No build or run of `postfiatd`, `validator-keys` or the sidecar. |

The vectors were generated with Python libraries (`cryptography`,
`dilithium-py`, `cbor2`, `base58`) and the repository's pure-Python
`receipt_hash`, not with the `validator-keys` binary. That `validator-keys sign`
output is accepted rests on reading its source (specification, "Source
checked"), not on a run recorded here.

## 8. What is not proven

Each item is labelled. "Assumption" means the proofs use it and nobody here
can prove it. "Conjecture" means it is believed, but neither proven nor used
as a premise; each row says how far it is tested.

| Item | Label | What breaks if it is false |
| --- | --- | --- |
| A1 Ed25519 EUF-CMA (classical) | Assumption | T1, T2, T4, T5, T6(d) for Ed25519 keys. Note: a quantum computer breaks it. |
| A2 hash-then-sign secp256k1 with SHA512Half EUF-CMA (classical) | Assumption; known ECDSA proofs are in idealized models (generic group or random oracle) | Same as A1, for secp256k1 keys. |
| A3 ML-DSA-65 EUF-CMA with context | Assumption | T3, T5 item 3, T6(d): someone could bind another person's new key and put its owner on hold. |
| A4 SHA-256 collision resistance | Assumption | The computational body-binding consequences used by T4, T5 and T6(d) lose their collision-probability guarantee. L4 itself still holds: different bodies with equal `M` explicitly exhibit a SHA-256 collision. |
| A5 SHA-512Half collision resistance | Assumption, used by no proof | A2, and with it everything A2 supports for secp256k1 keys. |
| A6 implementation matches D1 to D8 | Assumption, tested by the vectors and by three independent byte-for-byte rebuilds of `M` and `H` | Any claim, depending on the deviation. |
| A7 libraries implement the named algorithms | Assumption, tested by the vectors and by an independent verification of both halves of the 4 accepted vectors | As A6. |
| A8 nobody signs the receipt prefix for another purpose | Assumption about operator behaviour and other software | T2's final step ("signed as a receipt"). The hypotheses of T4(a) and T6(d) may then fail; the claims, which assume them, still hold as stated. |
| A9 the list of old-key signing uses is complete | Assumption; built from the specification, two reviews and the `postfiatd` sources cited in A9, not from a full audit of `postfiatd` | T2 for any missing use that can emit the receipt prefix. If a secp256k1 key ever signed an attacker-chosen raw digest, the T1 reduction for that key, and everything built on T1. |
| A10 `ctx*` is used only by the maker | Assumption; checked by search on 30 November 2026 only | The assertion that every `ctx*` signing query came from the receipt maker can fail. T3 and T3b's fresh-pair guarantees still hold under A3; T6(d) still requires its explicit signing-history premise. |
| A11 honest keys stay secret | Assumption | T1 to T5 and T6(d) for the leaked key (see "What is not claimed"). T6(a) to (c) still hold, since they use D10 only, but they then count a thief's receipt as the key's. |
| A12 consumer inputs are correct and pinned | Assumption | The meaning of T4 and T6, not their truth: a consumer with the wrong round admits the wrong receipts, and T6(a) to (c) still hold for the set it holds. Even when it holds, it says nothing about the deadline ledger hash and sequence a receipt names: Check does not compare them (Section 5.5). |
| The game of D11: receipt-prefixed and `ctx*` signing queries come with their bodies | Restriction of the model, not an assumption about real tools; `validator-keys sign` signs any text | T4(a), the attribution step of T4(b) and T6(d) have no proof for opaque receipt-prefixed messages signed without a body. T1, T3, T5 and the message-level part of T2 do not use it. |
| Completeness: every honestly made receipt is accepted | Conjecture, tested by 4 accepted vectors and make/check round trips | Honest operators refused; no security loss. |
| `validator-keys sign` output passes D6 | Conjecture; read from source, not tested by a recorded run | Honest operators refused. |
| The consumer rule D10 is implemented as written | Not built: no consumer implements it yet | T6 describes the rule, not any code. |
| The multi-user bounds are tight | Not claimed | Only the constants `n_Ed`, `n_secp`, `n_new` in the bounds. |

**Quantum horizon.** A1 and A2 fail against a large quantum computer, which
can recover an old secret key from its public key and then sign anything. From
that moment old-key halves prove nothing. The receipt's value rests on the
consumer pinning the receipt set (by the deadline ledger) while A1 and A2 still
hold. This paper does not say how long that is.

## 9. Related work

- **XRPL validator manifests.** The old network already binds two keys: a
  manifest names a master key and an ephemeral signing key, carries a signature
  by each, and is framed with the `MAN\0` hash prefix [1]. Revocation is a manifest
  with the maximum sequence. The receipt follows the same pattern across two
  chains, but has no sequence and no revocation.
- **OpenPGP subkey binding.** RFC 4880 §5.2.1 [2] (now RFC 9580 [3]) defines a subkey
  binding signature (by the primary key) and, for signing subkeys, a primary key
  binding signature made by the subkey (the "back signature"). The back signature stops an
  attacker from attaching someone else's signing subkey to its own primary key.
  T3 and T6(d) are the same idea: the new key must sign, or anyone could claim
  it.
- **X.509 root key update.** RFC 4210 §4.4 [4] has a CA publish OldWithNew and
  NewWithOld certificates when it changes its key, so each key vouches for the
  other.
- **The Update Framework (TUF)** [5, 6]. A new root metadata file must be signed by a
  threshold of the old root keys and a threshold of the new ones; the same
  "old approves, new accepts" pattern, with thresholds and versions.
- **Ethereum's BLS-to-execution change (Capella)** [7]. A validator's BLS withdrawal
  key signs a one-time change of withdrawal credentials. The signing domain
  mixes in the chain's `genesis_validators_root`, which binds the message to one
  chain, as T4 does here. Only the old key signs, because the new value is an
  address, not a key that must consent.
- **Hybrid and composite signatures.** Bindel, Herath, McKague and Stebila
  (PQCrypto 2017) [8] define combiners for a classical and a post-quantum signature
  and the property that one cannot strip a component and present the rest as a
  standalone signature. Bindel and Hale (2023) [9] refine non-separability. The IETF
  LAMPS working group's composite ML-DSA drafts [10] pursue the same idea for
  certificates. The receipt is a
  parallel combiner (both keys sign the same `M`); its separability is limited
  by the receipt prefix and by `M` naming both keys (T2, T3b, T5), not by a
  combiner construction.
- **Cross-protocol attacks.** Kelsey, Schneier and Wagner (1997) [11] describe the
  chosen-protocol attack: a key used in two protocols lets one protocol's
  signatures be used in the other. The prefix argument of L5 is the standard
  defence. Degabriele and others (CT-RSA 2012) [12] analyse joint security of
  encryption and signatures under one key in EMV.
- **Provable security of the primitives.** Brendel, Cremers, Jackson and Zhao
  (IEEE S&P 2021) [13] analyse Ed25519 and its verification variants. Brown (2005) [14]
  and Fersch, Kiltz and Poettering (CCS 2016) [15] analyse ECDSA. FIPS 204 (2024) [16]
  specifies ML-DSA and its context string. Galbraith, Malone-Lee and Smart
  (2002) [17] and Menezes and Smart (2004) [18] treat signatures in the multi-user setting
  and key substitution.

### References

1. Ripple, [validator-keys-tool](https://github.com/ripple/validator-keys-tool)
   at `05742108`, the commit `postfiatd` builds: `src/ValidatorKeys.cpp`
   (manifests signed under the `MAN\0` prefix, revocation with the maximum
   sequence) and `doc/validator-keys-tool-guide.md`; and
   [postfiatd](https://github.com/postfiatorg/postfiatd)
   `include/xrpl/protocol/HashPrefix.h`.
2. J. Callas, L. Donnerhacke, H. Finney, D. Shaw and R. Thayer, *OpenPGP
   Message Format*, [RFC 4880](https://www.rfc-editor.org/rfc/rfc4880), IETF,
   2007.
3. P. Wouters, D. Huigens, J. Winter and Y. Niibe, *OpenPGP*,
   [RFC 9580](https://www.rfc-editor.org/rfc/rfc9580), IETF, 2024.
4. C. Adams, S. Farrell, T. Kause and T. Mononen, *Internet X.509 Public Key
   Infrastructure Certificate Management Protocol (CMP)*,
   [RFC 4210](https://www.rfc-editor.org/rfc/rfc4210), IETF, 2005.
5. *The Update Framework Specification*,
   [theupdateframework.github.io/specification](https://theupdateframework.github.io/specification/latest/).
6. J. Samuel, N. Mathewson, J. Cappos and R. Dingledine, *Survivable Key
   Compromise in Software Update Systems*, ACM CCS 2010.
7. Ethereum consensus specifications, *Capella: The Beacon Chain*
   (`process_bls_to_execution_change`),
   [consensus-specs](https://github.com/ethereum/consensus-specs/blob/dev/specs/capella/beacon-chain.md).
8. N. Bindel, U. Herath, M. McKague and D. Stebila, *Transitioning to a
   Quantum-Resistant Public Key Infrastructure*, PQCrypto 2017, LNCS 10346.
9. N. Bindel and B. Hale, *A Note on Hybrid Signature Schemes*, IACR
   Cryptology ePrint Archive, 2023.
10. IETF LAMPS working group, *Composite ML-DSA for use in X.509 Public Key
    Infrastructure*, Internet-Draft
    [draft-ietf-lamps-pq-composite-sigs](https://datatracker.ietf.org/doc/draft-ietf-lamps-pq-composite-sigs/).
11. J. Kelsey, B. Schneier and D. Wagner, *Protocol Interactions and the
    Chosen Protocol Attack*, Security Protocols Workshop 1997, LNCS 1361.
12. J. P. Degabriele, A. Lehmann, K. G. Paterson, N. P. Smart and M. Strefler,
    *On the Joint Security of Encryption and Signature in EMV*, CT-RSA 2012,
    LNCS 7178.
13. J. Brendel, C. Cremers, D. Jackson and M. Zhao, *The Provable Security of
    Ed25519: Theory and Practice*, IEEE Symposium on Security and Privacy 2021.
14. D. R. L. Brown, *Generic Groups, Collision Resistance, and ECDSA*, Designs,
    Codes and Cryptography 35, 2005.
15. M. Fersch, E. Kiltz and B. Poettering, *On the Provable Security of
    (EC)DSA Signatures*, ACM CCS 2016.
16. NIST, *Module-Lattice-Based Digital Signature Standard*, FIPS 204, 2024,
    [doi:10.6028/NIST.FIPS.204](https://doi.org/10.6028/NIST.FIPS.204).
17. S. D. Galbraith, J. Malone-Lee and N. P. Smart, *Public Key Signatures in
    the Multi-User Setting*, Information Processing Letters 83, 2002.
18. A. Menezes and N. P. Smart, *Security of Signature Schemes in a Multi-User
    Setting*, Designs, Codes and Cryptography 33, 2004.

## 10. Open questions

1. **A readable message.** Should a v2 receipt sign readable text (chain, round,
   account, full new-key hash in words) so that an operator can see what it
   signs? That would weaken the helper attack at its source. It changes the
   signed bytes and every port.
2. **Machine check.** T1 to T5 in a symbolic model (perfect signatures and
   hashes) fit a tool such as Tamarin or ProVerif. L1 to L4 are small enough for
   a proof assistant, and L1 to L3 for property testing against a reference
   parser.
3. **Tight multi-user bounds.** Multi-user EUF-CMA results for Ed25519 and
   ML-DSA would remove the factors `n_Ed`, `n_secp` and `n_new`.
4. **A9 completeness.** A full list of every way `postfiatd`, `validator-keys` and
   operator tooling can make an old master key sign, with the first bytes of
   each format.
5. **Revocation and leaked keys.** Should the consumer also require the old
   key's latest manifest at the deadline ledger not to be revoked?
6. **Quantum deadline.** How late may a receipt be pinned before A1 and A2 stop
   being reasonable?
7. **Task Node as a full consumer.** Task Node must check both halves and
   enforce D10; until then T6(d) does not hold there.
8. **The deadline ledger.** Should a consumer, or a later check version, take
   the expected deadline ledger hash and sequence and compare them with `h`
   and `s`? Today nothing does (Section 5.5).
9. **Signing without a body.** Can T4 and T6(d) be proven for an opaque
   receipt-prefixed text that an operator signs without any body (Section 2.1),
   or should the specification tell operators never to sign such text?

## 11. Next steps

Done: proof check round 1 (P01 to P06, corrected in `f2419e7fe`), round 2 by an
independent reader (no findings), and a final read (its corrections are in this
revision). Open:

1. A machine check where one applies (open question 2): L1 to L4 in a proof
   assistant, T1 to T5 in a symbolic tool. Until then, no claim here is checked
   by a machine.
2. The Text Improvement Harness full gate, as required by the repository's
   research-specification pipeline. Its first run, on `f2419e7fe`, stopped
   after 14 of 15 judge answers and gave no gate score. Only after a compliant
   gate can this document be locked.
