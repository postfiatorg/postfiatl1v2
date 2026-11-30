# Two-key validator receipt v1

30 November 2026. Offline proof of control, not admission or a live account
binding. No validator store, RPC, Task Node account or consensus state changes.

## Existing identity and compatibility

The identity body is **exactly** `GenesisIdentityReceiptBodyV1` from
`crates/types/src/genesis_registry.rs`: version 1, decoded 33-byte old master
key, 1952-byte ML-DSA-65 public key, chain ID, genesis-round ID, deadline ledger
hash/sequence and expiry close time. Its deterministic CBOR and
`receipt_hash()` (the registry's `identity_receipt_digest`) are unchanged.
All round/deadline/expiry fields remain required; never invent launch values.
An operator cannot finalize this receipt before those inputs are chosen.

The account/date requested for onboarding are **additional signed context**,
not new fields silently inserted into the frozen eight-field genesis body.
This document defines a detached, text-signable envelope around that body.
It is NOT the two binary signature messages described in the earlier
[genesis launch specification §3.2](../architecture/l1v2-testnet-genesis-and-launch-spec.md#32-identity-bridge-fork-key-l1v2-key).
That shadow-only format and its hashes are not changed or claimed as accepted
by these commands. A future admission consumer must explicitly select this
envelope and enforce its admission policy. The checker requires an independently
supplied chain, old master key and genesis-round ID; its optional deadline-close
time enforces expiry. The consumer must pin the deadline ledger and enforce
uniqueness; signature validity alone does not grant admission.

## Exact signed bytes

Let `B` be this eight-entry canonical CBOR map, with integer keys 1 through 8
in ascending order, all required, definite lengths and shortest encodings
(the layout in `crates/types/src/genesis_registry.rs`):

| CBOR key | Field | CBOR value |
| --- | --- | --- |
| 1 | `version` | uint, exactly 1 |
| 2 | `fork_master_key` | bstr33, decoded `old_master_public_key` |
| 3 | `mldsa_public_key` | bstr1952, decoded `new_mldsa_public_key_hex` |
| 4 | `chain_id` | tstr |
| 5 | `genesis_round_id` | tstr |
| 6 | `deadline_ledger_hash` | bstr32, decoded `deadline_ledger_hash_hex` |
| 7 | `deadline_ledger_seq` | uint |
| 8 | `expiry_close_time` | uint |

Let `H = SHA-256(uint16_be(24) || ASCII("L1V2_IDENTITY_RECEIPT_V1") || B)`;
the length is the domain's actual byte length (use the existing
`receipt_hash()` implementation, not a JSON hash).
Let `C` be deterministic CBOR `[bstr(H), tstr(tasknode_account), tstr(issued_at)]`
using definite lengths and shortest integer/length encodings. The **same**
message `M` for both signatures is:

```text
ASCII("L1V2_IDENTITY_RECEIPT_V1:") || ASCII(lowercase_hex(C))
```

There is no trailing newline, NUL, hex decoding of M, JSON serialization,
Unicode normalization or implicit signing prefix. Version, chain, both keys
and all genesis fields are bound through H; account/date are bound through C.
The complete envelope's stable `receipt_id` is lowercase hex SHA-256(M), not
H. H alone does not bind the account/date. Signatures are excluded from the
ID, so re-signing an unchanged statement is the same statement.

- Old Ed25519 key: sign the **raw M bytes**, producing a 64-byte signature.
- Old secp256k1 key: ECDSA over the **first 32 bytes of SHA-512(M)**, strict DER,
  low-S, exactly as `validator-keys sign` emits. No SHA-256 substitution.
- New key: pure ML-DSA-65 over M, with FIPS 204 context
  `postfiat-l1-v2/validator-two-key-receipt/v1`, producing 3309 bytes.
  The maker verifies the old signature before signing with the new key.

Source checked: [`validator-keys` at 4c0fb75](https://github.com/ripple/validator-keys-tool/blob/4c0fb75eec9601c711645998c904507e87e910ae/src/ValidatorKeys.cpp#L250)
passes its argument bytes to [`libxrpl 3.2.0 sign`](https://github.com/XRPLF/rippled/blob/3.2.0/src/libxrpl/protocol/SecretKey.cpp#L209)
and prints signature hex. It signs with the master, not the delegated hot key.
Task Node's [`validator-identity.js at 0c15d27`](https://github.com/postfiatorg/tasknode/blob/0c15d2780aa1bba18146958b30cc172ea0a2604d/server/validator-identity.js)
uses the same node-public decoding and old-signature rules. Its expiring
`pf-tasknode:...` challenge, authenticated account check and active-key
uniqueness remain separate: this receipt is not that challenge, and its
account label alone is not proof of access to a Task Node account. As inspected
on 30 November 2026, that Task Node verifier checks **the old-key half only**:
it does not rebuild this envelope or verify its ML-DSA signature. A full Task
Node receipt check must call this binary or use a port tested against all the
shared vectors, including raw JSON refusals and the ML-DSA context.

## JSON and refusal rules

The closed JSON object has exactly `schema`, `body`, `old_signature_hex` and
`new_signature_hex`. `schema` is `postfiat.validator_two_key_receipt.v1`.
`body` has exactly these required fields:

| Field | Value / bound |
| --- | --- |
| `domain` | `L1V2_IDENTITY_RECEIPT_V1` |
| `version` | integer 1 |
| `chain_id` | nonempty UTF-8, at most 256 bytes; exact caller-supplied chain |
| `old_master_public_key` | canonical XRPL node-public base58check, token 28, 33 bytes: ED+Ed25519 or compressed 02/03+secp256k1 |
| `new_mldsa_public_key_hex` | exactly 3904 lowercase hex characters |
| `tasknode_account` | empty, or at most 256 ASCII letters/digits/underscore/hyphen/colon/dot; no trimming |
| `issued_at` | valid Gregorian `YYYY-MM-DD`, years 0001–9999; a signed claim, not a trusted clock |
| `genesis_round_id` | existing nonempty UTF-8 field, at most 256 bytes |
| `deadline_ledger_hash_hex` | exactly 64 lowercase hex characters |
| `deadline_ledger_seq` | integer 1 through 2^62 |
| `expiry_close_time` | integer 1 through 2^62, in the old chain's close-time units |

The two signature fields are hex without a prefix; upper/lowercase are accepted
for compatibility with validator-keys output. No unknown or duplicate JSON
fields, floats for integers, trailing JSON, bad checksums/tokens/points, weak
Ed25519 keys, malformed/non-low-S DER, wrong lengths, invalid signatures,
wrong domain/version, or mismatch with the checker's independently supplied
chain/master/round identity is accepted. When `--deadline-close-time N` is
supplied, `expiry_close_time <= N` is refused as `receipt_expired`; N is an
unsigned 64-bit integer in the same old-chain close-time units. Omitting this
optional argument does not check expiry against any clock.
Input receipt/body files are bounded to
32 KiB; signature input to 256 bytes; new-key files to 1 MiB and private regular
files (0600/0400). Duplicate/unknown CLI options are refused. No overwrite.

Checking is offline and does not establish that a master key is registered,
not revoked, or still held by the historical operator. It does not establish
that a deadline ledger is finalized or the receipt was submitted on time.
The registry/admission consumer must check those facts against its own pinned
history, not values supplied solely by the receipt. A valid signature proves
key control, not legal identity or that keys were never shared.
An empty `tasknode_account` is valid but binds the two keys only: it never
chooses a payout account. A consumer must not pay the uploader or infer an
account from possession of a public receipt.

## Operator commands

Generate new keys with the existing `operator-onboarding-keygen` command;
keep its private `--validator-key-file` on the new signing machine. Put the
public `hot_public_key_hex` in `body.json` as `new_mldsa_public_key_hex`, along
with the operator's old nH... master public key and the fields above. A complete
body and complete receipt for each old-key algorithm are in
[vectors/validator-two-key-receipt-v1.json](vectors/validator-two-key-receipt-v1.json).
**All vector identities are disposable test identities, never operator keys.**

The new key is deliberately the **HOT validator key**, not the new-chain master
key: it is the genesis body's `mldsa_public_key` used by the launch registry.
After hot-key rotation, this receipt still proves both keys were held when it
was signed; the registry's own rotation (a versioned continuity receipt signed
by the current and replacement keys, per the
[genesis launch specification §4.3](../architecture/l1v2-testnet-genesis-and-launch-spec.md#43-evidence-handling-and-key-lifecycle))
carries the link forward. These commands neither rotate a key nor establish
which hot key is current.

**Sign only a message you printed yourself from your own body file.** Never sign
a message supplied by a helper or another person. Check the readable stderr
summary (chain, round, account and first 16 hex digits of SHA-256 of the decoded
new key) against your own inputs; a short fingerprint is a display aid, not an
identity or a substitute for the full key. The stdout message remains opaque.
`operator-onboarding-keygen` prints no fingerprint; compute your own from the
`hot_public_key_hex` it reported (public data only):
`python3 -c 'import hashlib,sys; print(hashlib.sha256(bytes.fromhex(sys.argv[1])).hexdigest()[:16])' HOT_PUBLIC_KEY_HEX`.

```bash
# Public inputs only; this prints the exact string to sign.
postfiat-node validator-receipt-make --body-file body.json --print-signing-message
# On the OLD machine, sign that exact single line with the existing tool:
validator-keys --keyfile /secure/validator-keys.json sign 'EXACT_PRINTED_MESSAGE' > old-signature.txt
# Transfer only that public signature back to the new signing machine.
postfiat-node validator-receipt-make --body-file body.json \
  --new-key-file new-validator.json --validator-id follower-1 \
  --old-signature-file old-signature.txt --out receipt.json
# The verifier supplies these expectations from its own trusted record:
postfiat-node validator-receipt-check --receipt-file receipt.json \
  --expected-chain-id CHAIN_ID --expected-old-public-key OLD_MASTER_NH_KEY \
  --expected-genesis-round-id ROUND_ID --deadline-close-time DEADLINE_CLOSE_TIME
```

Make/check print JSON on success (`accepted: true`); refusals have a named
reason on stderr and a nonzero exit. The check report contains every validated
body field at top level, including both keys, domain/version, chain, round,
deadline hash/sequence, expiry, account and date, plus `receipt_id` and
`identity_receipt_digest`. Consumers use these parsed values, not a second
parse of the receipt. A missing expected round is refused as
`missing --expected-genesis-round-id`; a different round as
`genesis_round_id_mismatch`.
Message-printing mode prints only M and one display newline to stdout (do not
sign that newline), with the readable JSON summary separately on stderr.
No production option imports
an old secret or signs as an old key. The new-key file is the existing
`ValidatorKeyFile` format; `--validator-id` selects exactly one ML-DSA-65 record.

A second receipt does not revoke the first. **Seats and back pay count once per
old master key per admission scope**, never once per `receipt_id`. Identical
receipts deduplicate; receipts differing only in date or other non-mapping
fields cannot create an extra seat or payment. An admission scope is the
consumer's pinned chain and genesis round, not a scope chosen by an uploader.
If two valid receipts for one old master key in that scope bind different new
keys or accounts (including empty versus nonempty), put that old key **on hold
for manual conflict resolution**. Count no seat or back pay for it until that
step resolves the conflict. There is no first-wins or last-write-wins rule.
Consumers also enforce new-key uniqueness: if valid receipts from two different
old master keys in that scope bind the same new key, put **both** old keys on
hold for the same manual step, as for a conflict. These are consumer admission rules;
the offline commands do not maintain a receipt registry, resolve conflicts,
revoke receipts, rotate keys or register anything on chain.

## Shared tests

`cargo test -p postfiat-node --lib validator_receipt --locked` reads the shared
vector file and checks exact messages, existing identity digests and outcomes.
`scripts/test-validator-receipt-vectors.py --node PATH` runs the same vectors
through the public command. Tests also exercise make/check with fresh keys,
closed parsing, output no-clobber, and signature refusal before new-key access.
No test secret is stored in the vector file. A vector's `receipt_json`, when
present, is the exact input text and takes precedence over its convenience
`receipt` object: do not parse/reserialize it before testing duplicate-key
refusal. Every vector carries independently supplied chain, old-key and round
expectations; `deadline_close_time` is optional. The vectors include high-S,
trailing/non-minimal DER, checksum/token errors, uppercase key hex, duplicate
JSON keys, floating-point integers, invalid accounts, empty ML-DSA context,
and a changed account re-signed by the old key with the new signature stale.
Each of these breaks only its named rule: with that rule relaxed it would be
accepted (invalid-account vectors carry both signatures over that account;
checksum/token vectors keep the key bytes and expect the changed string), so a
port passes them only by enforcing each rule itself.
Regenerate public vectors with `scripts/generate-validator-receipt-vectors.py`;
fresh disposable keys remain in memory only.
