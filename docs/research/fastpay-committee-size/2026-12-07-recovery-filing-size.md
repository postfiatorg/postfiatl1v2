# What a FastPay recovery filing holds, and a format that fits 16 validators, 7 December 2026

**Question.** On the root-key validator profile the validator set is capped at 7
because a FastPay recovery filing must fit in 131,072 B. What is in that filing, how
does it grow with the number of validators, and which encoding lets 16 or more fit?

**Answer.** The cancel filing at 5 of 7 signers is 117,682 B because every ML-DSA-87
signature and key is written as hex text and every cancel attestation repeats the
domain, the lock ID and the whole input list; it passes 131,072 B at 8 validators with
the longest allowed strings. Carrying the same signed bytes in binary with one shared
attestation header fits 31 validators (16 with a margin of 1.5), and also taking the
owner key and domain from the ledger and naming recipients by a 48 B digest fits 38
(25 with that margin, at 16 inputs).

## What was worked out

- Commit `044fc9791` on `main` (contains #568 as `1d01597dc`).
- Measured: the existing test
  `root_fastpay_maximum_all_seven_responses_and_first_illegal_order`
  (`crates/node/tests/fastpay_profile_limits.rs`) builds both filings with
  `build_fastpay_recovery_filing`, real ML-DSA-87 keys and seven responses trimmed to
  five. It printed `signed_order=59636 certificate=106098 decision=117660
  reveal_filing=106120 cancel_filing=117682`. A scratch test with the same builder
  printed ML-DSA-87 sizes of 2,592 B (public key) and 4,627 B (signature), reproduced
  the longest-string filings of 108,195 B and 120,312 B, and showed that the encoder
  refuses a 64-input cancel at 5 of 7 (`LengthExceeded`).
- Read: the filing is `FastLanePrimaryTransactionV1` (tag 6 reveal with the full
  certificate, tag 7 cancel with `FastPayRecoveryDecisionRequestV1`,
  `crates/types/src/fastpay_recovery_types.rs:1217`). The 131,072 B limit is the
  canonical encoder itself (`FASTSWAP_MAX_INTENT_BYTES`,
  `crates/types/src/fastswap_types.rs:14`, checked at `:2071`). Execution requires each
  attestation's domain, epoch, lock ID and inputs to equal the order's
  (`crates/execution/src/owned_transfer_recovery.rs:1670-1680`), so those copies carry
  nothing the receiver does not already have. The quorum is `n − ⌊(n−1)/3⌋`
  (`fastpay_recovery_types.rs:253-255`).
- Computed: the size formulas below and the three formats A, B and C. Formats A, B
  and C are not built; their sizes are arithmetic from the field sizes of the
  measured filing.

The 117,682 B cancel at 5 of 7 with 16 inputs, 8 outputs and 4 memos of 512 B:

| Part | Bytes |
| --- | ---: |
| Outer frame, decision tag, schema, height, length | 22 + 46 + 53 + 8 + 8 = 137 |
| Signed order: 8 recipient keys in hex (41,696 with their fields), owner key in hex (5,192), owner signature in hex (9,262), 16 inputs (1,800), memos (1,128), domain and the rest | 59,636 |
| Attestation list tag and count | 66 + 8 = 74 |
| 5 attestations, each 9,262 B of hex signature plus a 2,297 B copy of domain, lock ID and inputs, plus 8 | 5 × 11,567 = 57,835 |
| Total | 117,682 |

Formula with q signers, k inputs and validator IDs of 11 B (each longer ID adds its
extra bytes once per signer):

- today: cancel = 58,055 + 112k(q + 1) + 9,764q + 11q (the same as `fast-lanes-v1.md`
  Section 6.3);
- A, one shared attestation header, hex kept: 58,055 + 112k + 9,270q + 11q;
- the compact encoding named in `fast-lanes-v1.md` Section 6.3 (binary votes, shared
  header, order still in hex): 58,055 + 112k + 4,643q + 11q;
- B, every signature, key and ID in binary, votes naming a committee index, lock ID
  recomputed: 29,319 + 56k + 4,628q;
- C, B plus owner key and domain read from the ledger and recipients named by a 48 B
  digest (a new order version): 6,257 + 56k + 4,628q.

## Numbers

Cancel filing (the larger of the two), in bytes. The limit is 131,072 B; 1.5 is the
margin of `validator-set-size-v1.md` S3, since `fast-lanes-v1.md` Section 6.3 has no
margin rule of its own.

| Format | Inputs | 7 (q 5) | 16 (q 11) | 22 (q 15) | 25 (q 17) | Largest n | Largest n at 131,072 / 1.5 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Today, hex text | 16 | 117,682 | 187,084 | 233,352 | 256,486 | 8 (7 with longest strings) | 2 |
| Today, hex text | 64 | 149,938 | 251,596 | 319,368 | 353,254 | 4 | 1 |
| A, shared header | 16 | 106,252 | 161,938 | 199,062 | 217,624 | 10 | 2 |
| A, shared header | 64 | 111,628 | 167,314 | 204,438 | 223,000 | 10 | 2 |
| Named compact encoding | 16 | 83,117 | 111,041 | 129,657 | 138,965 | 22 | 7 |
| Named compact encoding | 64 | 88,493 | 116,417 | 135,033 | 144,341 | 20 | 5 |
| B, all binary | 16 | 53,355 | 81,123 | 99,635 | 108,891 | 31 | 17 |
| B, all binary | 64 | 56,043 | 83,811 | 102,323 | 111,579 | 31 | 16 |
| C, binary and ledger references | 16 | 30,293 | 58,061 | 76,573 | 85,829 | 38 | 25 |
| C, binary and ledger references | 64 | 32,981 | 60,749 | 79,261 | 88,517 | 38 | 23 |

The named compact encoding gives 116,417 B at 11 of 16 with 64 inputs, which agrees
with the spec's estimate of 116 to 117 KB. It reaches 22 only at 16 inputs and does
not reach 25.

What each format changes:

- A: the cancel request encoding and `verify_fastpay_cancel_attestations_v1`; the
  receiver rebuilds each attestation from the order and the committee. Signers and
  stored state do not change, and nothing that a validator checked before is lost.
- B: a new filing codec beside tags 6 and 7, and the builders in the node, the WASM
  wallet and the web wallet. Signers keep signing the same hex-text messages; the
  receiver turns the binary fields back into hex before verifying. The receiver needs
  the committee of the named epoch to map indices to validators, which it already
  needs to check the signatures. Nothing new is stored, and the committed certificate
  form can stay as it is.
- C: everything in B, plus a new order version (outputs name a digest instead of a
  full key), which changes what owners sign, the lock preimage, the signer guard and
  the wallets. Validators must keep the owner's key rows for the whole recovery
  window; a node restored without that row cannot check the filing.

## How to repeat

```
cargo test -p postfiat-node --features new-devnet-accounts --test fastpay_profile_limits \
  root_fastpay_maximum_all_seven_responses_and_first_illegal_order -- --nocapture --exact
```

The table:

```
python3 -c '
q=lambda n:n-(n-1)//3
F={"today":lambda n,k:58055+112*k*(q(n)+1)+9775*q(n),"A":lambda n,k:58055+112*k+9281*q(n),
"named":lambda n,k:58055+112*k+4654*q(n),"B":lambda n,k:29319+56*k+4628*q(n),"C":lambda n,k:6257+56*k+4628*q(n)}
for f,g in F.items():
  for k in(16,64):print(f,k,[g(n,k) for n in(7,16,22,25)],max(n for n in range(1,80) if g(n,k)<=131072),max([n for n in range(1,80) if g(n,k)<=131072/1.5] or [0]))'
```

The scratch test that printed each part is not in the repository; the formulas above
and this script give every number in the table.

## Not measured

- Formats A, B and C and the named compact encoding are not built; their sizes are
  computed.
- B assumes every packed field is lower-case hex when it is signed; no such check was
  found for output keys and input IDs, so B may need a rule at signing or a flag per
  field.
- The JSON body on the RPC (capped at 262,144 B) must also carry the binary form.
- Unwrap filings, block limits for several large filings in one block, and the FastPay
  RPC v2 frames were not sized.
- No run on separate machines; the sizes do not depend on the network.

## Links

- [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568): the cap of 7 and the
  measured 106,120 B and 117,682 B.
- [FastPay and FastSwap on Post Fiat](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/docs/specs/fast-lanes-v1.md),
  Section 6.3: the hex-text formulas, the erratum, and the target for the compact
  recovery encoding.
- [Validators that fit in one FastPay certificate](2026-12-07-validators-per-fastpay-certificate.md): the certificate sizes of the compact certificate of Section 5.2.
- [#573](https://github.com/postfiatorg/postfiatl1v2/pull/573) (draft): Section 4.3 of
  the validator set size spec, the question which number limits the validator set.
