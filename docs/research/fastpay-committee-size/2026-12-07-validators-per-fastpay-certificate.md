# Validators that fit in one FastPay certificate, 7 December 2026

**Question.** The FastPay committee must equal the active validator set. How many
validators can sign the largest legal FastPay order and still stay inside the
131,072 B request limit?

**Answer.** With the compact certificate of `fast-lanes-v1.md`, which is not built
yet, the largest order fits up to 22 validators; at 25 validators it would be
136,748 B, 5,676 B over. With the encoding `main` uses today, the cap in the code is
7.

## What was worked out

This is arithmetic from the byte table published in `fast-lanes-v1.md` Section 6.3
(v1.2, on `superstructure/manifests` at `fc4d9698a`). Nothing was measured for this
record.

- The table gives the largest order's compact certificate at 16 validators
  (11 signers) and at 22 (15 signers). The difference, 18,528 B over 4 signers, is
  4,632 B per added signer.
- Signers are `floor(2n / 3) + 1` for `n` validators.
- The limit is the 131,072 B of a recovery filing (`FASTSWAP_MAX_INTENT_BYTES`,
  `crates/types/src/fastswap_types.rs:14`), which the spec also proposes for the
  FastPay frame.
- On `main` at `1d01597dc`, `FASTPAY_LAUNCH_COMMITTEE_CAP = 7`
  (`crates/types/src/fastpay_recovery_types.rs:56`), because `main` still encodes
  signatures and keys as hex text in a recovery filing.

## Numbers

| Validators | Signers | Compact certificate of the largest order (64 inputs) | Against 131,072 B |
| --- | --- | --- | --- |
| 7 | 5 | 81,164 B | 49,908 B spare |
| 16 | 11 | 108,956 B | 22,116 B spare |
| 22 | 15 | 127,484 B | 3,588 B spare |
| 23 | 16 | 132,116 B | 1,044 B over |
| 25 | 17 | 136,748 B | 5,676 B over |
| 35 | 24 | 169,172 B | 38,100 B over |

The rows for 16, 22, 23 and 35 equal the spec's own figures. The rows for 7 and 25
come from the same rule. With today's hex-text encoding the spec reports measured
filings of 106,120 B (reveal) and 117,682 B (cancellation) at 5 of 7 signers with
16 inputs, which is why `main` stops at 7.

## How to repeat

```
python3 -c 'for n in (7,16,22,23,25,35): q=2*n//3+1; c=108956+(q-11)*4632; print(n, q, c, 131072-c)'
```

## Not measured

- No certificate at 23, 25 or 35 validators was built or sent.
- The compact certificate and the compact recovery encoding do not exist yet; the
  spec estimates the real encoding at about 116 to 117 KB at 11 of 16, more than the
  108,956 B used here.
- The transport wrapper and new account fields still have to fit in the spare bytes.

## Links

- [FastPay and FastSwap on Post Fiat](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/docs/specs/fast-lanes-v1.md), Section 6.3:
  the byte table, the caps of 16 and 22, and the erratum on the hex-text encoding.
- [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568): the cap of 7 on `main`.
- [What a FastPay recovery filing holds](2026-12-07-recovery-filing-size.md): why `main`'s recovery filing stops at 7 validators, and encodings that fit 16 to 38.
- [#573](https://github.com/postfiatorg/postfiatl1v2/pull/573) (draft): Section 4.3 of
  the validator set size spec, which uses this result to ask which number limits the
  new chain's validator list.
