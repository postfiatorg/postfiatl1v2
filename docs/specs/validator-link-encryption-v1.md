# Validator link encryption v1 (`pflink/1`)

30 November 2026. Implements decision 9 of pillar 11 (network scaling and
expanded testing, section 7.6): the validator link gets its own encryption,
and each validator has a public address. Code: `crates/network/src/link.rs` (protocol) and
`crates/node/src/transport_link.rs` (how the validator service uses it).

## What it does

Every connection between two validators can start with a short handshake.
After it, both sides know who the other is, and every byte is encrypted and
authenticated. A machine that is not in the validator set cannot get past
the first message, and cannot make a validator do expensive work.

The transport messages inside the link do not change. They keep their own
ML-DSA envelope signatures.

## Why a small custom handshake and not rustls

The node already uses rustls 0.23 with the `ring` provider. We looked at
using it here and chose not to:

- **Post-quantum key exchange.** rustls offers `X25519MLKEM768` only with the
  `aws-lc-rs` provider (a C and CMake build). With `ring` we would write our
  own key-exchange group anyway.
- **Identity.** We would need raw public keys or certificates carrying
  ML-DSA-65, a custom signing key that calls our signer process, and custom
  verifiers on both sides. The signer would have to sign the TLS
  `CertificateVerify` message, which has no room for our ML-DSA context.
- **Who pays first.** In TLS 1.3 the server signs in its first reply,
  before the client has proven anything. Any stranger could make a validator
  sign (and use its signer process) once per connection. Our order makes the
  dialer prove itself first.

So the handshake is our own, but every part of it is a known pattern:

- **Shape:** SIGMA-I ("sign and MAC"), the pattern behind the TLS 1.3 and
  IKEv2 handshakes. Each side signs the transcript and sends a MAC keyed
  from the shared secret.
- **Key schedule:** TLS 1.3 (RFC 8446 section 7.1): HKDF-Extract, then
  Derive-Secret and HKDF-Expand-Label over a running SHA-256 transcript hash.
  Our labels start with `pflink1 ` instead of `tls13 `.
- **Hybrid key exchange:** ML-KEM-768 and X25519, combined as in the
  `X25519MLKEM768` TLS group: the ML-KEM secret, then the X25519 secret,
  into one HKDF-Extract.
- **Records:** ChaCha20-Poly1305 with the TLS 1.3 nonce (a per-direction IV
  XOR the record number).

The primitives come from crates already in `Cargo.lock`: `fips203` 0.4.3
(ML-KEM-768; same author as our vendored `fips204`) and `ring` 0.17.14
(X25519, ChaCha20-Poly1305, HKDF, HMAC, SHA-256). Both are pinned to the
exact version. No new package entered the lock file.

## Modes and rollout

The topology file has an optional field `link_encryption`:

| Mode | Listener accepts | Dialer sends |
| --- | --- | --- |
| `off` (or absent) | plaintext only | plaintext |
| `mixed` | both | the link first; plaintext only if the peer answers in plaintext |
| `required` | the link only | the link only |

`POSTFIAT_TRANSPORT_LINK_ENCRYPTION=off|mixed|required` on one host raises
its mode. It cannot lower the topology's mode.

`link_encryption` is not part of `topology_id`. Changing it does not break
the signed envelopes between validators that have not changed yet.

The rollout for a running network:

1. Release N ships the code. Each validator restarts on it with
   `POSTFIAT_TRANSPORT_LINK_ENCRYPTION=mixed`, one at a time. A dialer in
   mixed mode falls back to plaintext when a not-yet-upgraded peer answers
   its hello with a plaintext rejection line.
2. When all run release N in mixed mode, set `required` on each validator.
3. Release N+1 ships a topology with `"link_encryption": "required"` and
   public addresses as each peer's `host`.

A new chain sets `"link_encryption": "required"` in its first topology.

**Mixed mode protects nothing against an active attacker.** The listener
still accepts plaintext, and an attacker can make a dialer fall back. Mixed
mode is for one release, inside the existing private network.

## Public addresses

A peer's `host` in the topology is the address others dial. With `required`
it may be a public address or a DNS name. The validator service binds
`--bind-host` (default: its own `host`) on its `p2p_port`.

Plaintext listeners still refuse public and wildcard binds. With
`required`, the validator service may bind a public address, `0.0.0.0` or
`::`. The older single-purpose listeners (`transport-listen`,
`transport-batch-listen`, `transport-batch-serve`,
`transport-block-vote-listen`) stay plaintext and private-only.

## Handshake messages

Every handshake message starts with a 14-byte header:

| Bytes | Field |
| --- | --- |
| 8 | `PFLINK1\n` |
| 1 | version, `1` |
| 1 | type: 1, 2 or 3 |
| 4 | body length, big-endian |

The newline in the magic makes a plaintext-only listener read it as one bad
JSON line and answer at once. That answer is how a mixed dialer knows to
fall back.

**1. InitiatorHello** (dialer to listener), body:

| Bytes | Field |
| --- | --- |
| 32 | domain hash: SHA-256 of `postfiat-link/v1 domain\0`, then chain id, genesis hash (each with a 4-byte length) and the 4-byte protocol version |
| 8 | the dialer's clock, Unix milliseconds |
| 32 | random nonce |
| 1 + n | dialer node id (1 to 64 bytes) |
| 1 + n | listener node id it wants to reach |
| 32 | ephemeral X25519 public key |
| 1184 | ephemeral ML-KEM-768 encapsulation key |
| 3309 | ML-DSA-65 signature |

The signature covers `postfiat-link/v1 initiator hello\0` followed by
SHA-256 of the whole message before the signature (header included).

**2. ResponderHello** (listener to dialer), body:

| Bytes | Field |
| --- | --- |
| 32 | ephemeral X25519 public key |
| 1088 | ML-KEM-768 ciphertext, encapsulated to the dialer's key |
| 3309 | ML-DSA-65 signature over `postfiat-link/v1 responder hello\0` and `TH_kex` |
| 32 | responder Finished: HMAC-SHA-256 with the responder Finished key over SHA-256(message 1, message 2 up to here) |

`TH_kex` is SHA-256 of message 1 and message 2 up to the end of the
ciphertext.

**3. InitiatorFinished** (dialer to listener), body: 32 bytes, the
HMAC-SHA-256 with the initiator Finished key over `TH_final`, SHA-256 of
messages 1 and 2 in full.

Both signatures use the ML-DSA context `postfiat-l1-v2/transport-link/v1`.
The signer process (`validator-signer-serve`) signs under that context only
a message that is one of the two prefixes followed by exactly 32 bytes, so
the context cannot be used to obtain a signature over a vote, a proposal or
anything else.

## Key schedule

```
hs        = HKDF-Extract(salt = SHA-256("postfiat-link/v1 handshake salt"),
                         IKM  = mlkem_secret || x25519_secret)
i_hs      = Derive-Secret(hs, "i hs", TH_kex)
r_hs      = Derive-Secret(hs, "r hs", TH_kex)
fk_i      = HKDF-Expand-Label(i_hs, "finished", "", 32)
fk_r      = HKDF-Expand-Label(r_hs, "finished", "", 32)
master    = HKDF-Extract(salt = Derive-Secret(hs, "derived", SHA-256("")), IKM = 0^32)
i_traffic = Derive-Secret(master, "i ap traffic", TH_final)
r_traffic = Derive-Secret(master, "r ap traffic", TH_final)
key, iv   = HKDF-Expand-Label(traffic, "key" | "iv", "", 32 | 12)
```

All HKDF is HKDF-SHA-256. Each direction has its own key and IV.

## Records

A record is a 4-byte big-endian length, then a ChaCha20-Poly1305
ciphertext of the data followed by one content-type byte (data `0x17`,
close `0x15`), then the 16-byte tag. The length bytes are the additional
authenticated data. The nonce is the direction's IV XOR the 64-bit record
number, so a record that is dropped, repeated, reordered or changed fails
authentication.

At most 16 KiB of data goes in one record. A record that fails
authentication, or has a length out of bounds, closes the session: every
later read and write fails and the validator drops the connection.

**There is no rekey.** A session ends when one direction reaches 2^32
records, 2^40 bytes, or 24 hours. The dialer then connects again, with new
ephemeral keys.

## The listener's order of work

The listener does all cheap checks before any public-key operation:

1. **Admission, before reading a byte.** Unauthenticated connections are
   capped: 64 at once from addresses listed in the topology, 32 at once from
   all other addresses, and 8 at once from any one address. Over a cap, the
   connection is closed at once.
2. **The first message, under a 5-second deadline** for the whole
   handshake, re-armed before every read so a slow sender cannot stretch
   it. The body length must be in range before anything is allocated.
3. **Cheap checks:** the domain hash; the listener's own node id; a dialer
   node id that is in the active set (topology peers with an ML-DSA-65 key
   in the validator registry); a clock within 5 minutes; not already seen.
4. **One ML-DSA-65 verification**, at most 4 at once across all sources.
   An address may fail this check 8 times in a burst and earns one try back
   per second.
5. Only after that: the KEM encapsulation, X25519, and the listener's own
   signature.

Only completed sessions count toward `--max-connections`. Refused handshakes
do not end or restart the service.

A hello that passed its signature check is remembered until its time leaves
the 5-minute window. The same hello again is refused before any signature
check. A listener that restarted has forgotten it; it then answers, but the
replayed message 3 cannot match its fresh key exchange, and no session
starts.

## Threat model

Protected against an attacker on the network path:

- Reading validator traffic, now or later with a quantum computer
  (record-now-decrypt-later), as long as ML-KEM-768 or X25519 holds.
- Changing, dropping, repeating or reordering bytes undetected.
- Pretending to be a validator without its ML-DSA-65 key.
- Replaying a recorded handshake.
- Joining from a chain with another chain id, genesis hash or protocol
  version.
- Making a validator sign, encapsulate or run more than a bounded number of
  signature checks for strangers.

Not protected:

- **Traffic analysis.** Sizes, timing, and who talks to whom are visible.
  Node ids travel in the clear in message 1.
- **Denial of service at the IP layer.** Floods that fill the network link
  or the kernel's connection queue. A flood from many addresses can fill
  the 32 slots for unlisted addresses; listed addresses keep their own 64.
- **A stolen validator key.** It can open links as that validator until the
  registry changes. Old sessions stay confidential (ephemeral keys).
- **Clock trouble.** A validator whose clock is more than 5 minutes off
  cannot open links.
- **Mixed mode**, as above.
- **End of stream at a record boundary** without a close record is treated
  as an end, not an attack. Every transport message ends with a newline, so a
  cut message is still detected.

## Tests

- `cargo test -p postfiat-network link`: the NIST ACVP ML-KEM-768 vectors
  (key generation, encapsulation, decapsulation including implicit
  rejection), handshake success, a stranger and a wrong key refused, a
  replayed handshake refused, tampering at every part of a record, repeated
  records, session limits, admission caps, failure budgets.
- `cargo test -p postfiat-node --bin postfiat-node link`: two validators
  certify a block over the link on loopback with a wire capture that shows
  no plaintext; a flood of strangers during a round; the mixed-mode matrix;
  the bind rule.
- `cargo test -p postfiat-node --lib signer_signs_only_link`: the signer
  signs only handshake messages under the link context.

Not tested: links across real distance, real public addresses, and any
review by an outside cryptographer.
