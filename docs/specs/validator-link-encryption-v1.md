# Validator link encryption v1 (`pflink/1`)

30 November 2026, revised after the first security review. Implements
decision 9 of pillar 11 (network scaling and expanded testing, section 7.6):
the validator link gets its own encryption, and each validator has a public
address.

Code: `crates/network/src/link.rs` (protocol, admission, records) and
`crates/node/src/transport_link.rs` (how the validator service uses it).
Tests: `crates/network/src/link_tests.rs` and the `link` tests in
`crates/node/src/main_parts/tests/transport_batch_payload_tests.rs`.
Mutation test: `scripts/test-link-mutations`. Formal model:
`formal/pflink1/`.

## Status: read this first

**This is a custom handshake modelled on the TLS 1.3 key schedule. It has
had one internal security review. Before outside validators rely on it, it
needs an outside cryptographic review.** A ProVerif model of the handshake
is in `formal/pflink1/` (results below). It abstracts the primitives and
the byte layout and does not replace that review.

## What it does

Every connection between two validators can start with a short handshake.
After it, both sides know who the other is, and every byte is encrypted and
authenticated. A machine outside the validator set gets no further than the
first message, and cannot make a validator sign, encapsulate or run more
than a bounded number of signature checks.

The transport messages inside the link do not change. They keep their own
ML-DSA envelope signatures. On a link session the listener also requires
each envelope's sender (`frame.from`) to be the validator the session
authenticated.

## The pattern, stated plainly

A signed ephemeral Diffie-Hellman handshake with a listener challenge:

- The listener first answers with a fresh nonce and a cookie, like the
  IKEv2 cookie exchange or a TLS 1.3 HelloRetryRequest cookie.
- The dialer then signs the transcript, which includes that nonce. Only
  after checking that signature does the listener exchange keys and sign.
- The listener signs the transcript through its key exchange values. Both
  sides then send a key-confirmation MAC (Finished) over the transcript.
- Keys come from the TLS 1.3 key schedule (RFC 8446 section 7.1) over a
  hybrid ML-KEM-768 + X25519 secret.

It is **not SIGMA-I**: node ids travel in clear in message 1, so a passive
observer learns who talks to whom (it can already see the addresses).

## Why not rustls

The node already has rustls 0.23. A rustls build with a custom hybrid
key-exchange group (fips203 + X25519) and raw public keys carrying ML-DSA-65
could carry the link. We keep the custom handshake because:

- **Who pays first.** In TLS 1.3 the server signs in its first flight,
  before the client has proven anything. Any stranger could make a validator
  sign, and use its signer process, once per connection. Moving client
  authentication first is not something TLS allows.
- **The signer.** TLS signs `CertificateVerify` with no ML-DSA context;
  our signer refuses context-free signatures, by design. We would need a
  new signing mode for TLS's message shape.
- **Admission.** The findings that mattered most in review (replay cache,
  source tables, per-validator capacity, membership) are in the layer
  around the handshake. rustls would not remove that layer, and we would
  still write the hybrid group, the verifiers and the signing key.

The cost of this choice is that our handshake has none of TLS's review
history. That is why the status above says what it says.

## Message flow

Dialer D, listener L. Every message starts with a 14-byte header: the
magic `PFLINK1\n` (8 bytes), the version (1 byte, `1`), the message type
(1 byte), and the body length (4 bytes, big-endian). The newline in the
magic makes a plaintext-only listener read it as one bad JSON line and
answer at once.

```
D -> L  1 Hello      domain hash, D's highest version, D's nonce, D's id,
                     L's id, D's X25519 public key, D's ML-KEM-768 key
L -> D  2 Challenge  L's nonce, cookie
D -> L  3 Auth       L's nonce and cookie echoed, D's signature
L -> D  4 Accept     L's X25519 public key, ML-KEM ciphertext, L's
                     signature, L's Finished MAC
D -> L  5 Finished   D's Finished MAC
```

Message 5 needs no answer: D's first request follows it at once. A new
session costs two round trips before the first request; a pooled session
costs none.

### Bodies

| Message | Field | Bytes |
| --- | --- | --- |
| 1 Hello | domain hash: SHA-256 of `postfiat-link/v1 domain\0`, chain id and genesis hash (each with a 4-byte length), 4-byte protocol version | 32 |
| | highest version D speaks | 1 |
| | D's nonce | 32 |
| | D's node id, length-prefixed | 1 + 1..64 |
| | L's node id, length-prefixed | 1 + 1..64 |
| | D's ephemeral X25519 public key | 32 |
| | D's ephemeral ML-KEM-768 encapsulation key | 1184 |
| 2 Challenge | L's nonce | 32 |
| | cookie = HMAC-SHA-256(L's cookie key, `pflink1 cookie`, D's address as 16 bytes (IPv4 as `::ffff:a.b.c.d`), 30-second time bucket (8 bytes), L's nonce, SHA-256(message 1)) | 32 |
| 3 Auth | L's nonce and cookie, echoed | 64 |
| | D's ML-DSA-65 signature | 3309 |
| 4 Accept | L's ephemeral X25519 public key | 32 |
| | ML-KEM-768 ciphertext to D's key | 1088 |
| | L's ML-DSA-65 signature | 3309 |
| | L's Finished MAC | 32 |
| 5 Finished | D's Finished MAC | 32 |
| 0x7f VersionRefused | lowest and highest version L speaks | 2 |

### What is signed

Both signatures use the ML-DSA context `postfiat-l1-v2/transport-link/v1`.

- D signs `postfiat-link/v1 initiator hello\0 || TH_auth`, where `TH_auth =
  SHA-256(message 1 || message 2 || message 3 up to the signature)`. It
  covers both ids, both nonces, the cookie, the chain, and D's ephemeral
  keys.
- L signs `postfiat-link/v1 responder hello\0 || TH_kex`, where `TH_kex =
  SHA-256(messages 1 to 3 || message 4 up to the ciphertext)`.
- L's Finished is HMAC(responder Finished key, SHA-256(messages 1 to 3 ||
  message 4 up to its signature)). D's Finished is HMAC(initiator Finished
  key, `TH_final`), with `TH_final = SHA-256(messages 1 to 4)`.

The signer process (`validator-signer-serve`) signs under the link context
only one of the two prefixes followed by exactly 32 bytes. The context
cannot be used to get a signature over a vote, a proposal or anything else.

### Key schedule

```
hs        = HKDF-Extract(salt = SHA-256("postfiat-link/v1 handshake salt"),
                         IKM  = mlkem_ss || x25519_ss)
i_hs      = Derive-Secret(hs, "i hs", TH_kex)
r_hs      = Derive-Secret(hs, "r hs", TH_kex)
fk_i      = HKDF-Expand-Label(i_hs, "finished", "", 32)
fk_r      = HKDF-Expand-Label(r_hs, "finished", "", 32)
master    = HKDF-Extract(salt = Derive-Secret(hs, "derived", SHA-256("")), IKM = 0^32)
i_traffic = Derive-Secret(master, "i ap traffic", TH_final)
r_traffic = Derive-Secret(master, "r ap traffic", TH_final)
key, iv   = HKDF-Expand-Label(traffic, "key" | "iv", "", 32 | 12)
session id = HKDF-Expand-Label(master, "session id", TH_final, 32)
```

All HKDF is HKDF-SHA-256. Labels start with `pflink1 ` instead of `tls13 `.
The session id is public; it is for logs.

### Records

A record is a 4-byte big-endian length, then the ChaCha20-Poly1305
ciphertext of the data followed by one content-type byte (data `0x17`,
close `0x15`), then the 16-byte tag. The length bytes are the additional
authenticated data. The nonce is the direction's IV XOR the 64-bit record
number, so a record that is changed, dropped, repeated or reordered fails.
At most 16 KiB of data per record.

- A failed record closes the session. Every later read and write fails, and
  the validator drops the connection.
- A clean end is a close record, which must be empty. An end of stream
  without one is reported as a cut, not as a clean end. The validator
  service sends a close record when it ends a session.
- An empty data record is not an end of stream.
- **No rekey.** A session ends when one direction reaches 2^32 records,
  2^40 bytes, or 24 hours. The dialer then connects again with new keys.

## Test vectors

From `known_answer_handshake_and_key_schedule`: validator-0 dials
validator-1. The keys are ML-DSA-65 keys from seeds `[10; 32]` and
`[11; 32]`. Both sides sign deterministically with seed `[0x5a; 32]`.
Randomness is `SHA-256("pflink1 test random" || seed || counter)` with
seed 1 for the dialer and 2 for the listener, taken 32 bytes at a time:
dialer nonce, X25519 secret, ML-KEM `d`, ML-KEM `z`; then listener nonce,
ML-KEM `m`, X25519 secret. The cookie key is `[0x42; 32]`, the listener's
clock is 1764500000, the dialer's address is 127.0.0.1. The domain is
chain id `postfiat-link-test`, genesis hash `ab` x 32, protocol
version 1. The dialer sends `ping\n` and the listener `pong\n`.

| Value | Hex |
| --- | --- |
| SHA-256(message 1) | `87ee82e26c450a1d124f2e554c72bd90c319b77ea06209631784ef701be037c3` |
| message 2 | `50464c494e4b310a010200000040d5d2dcf7642b47090cd62592487b6eb642509845d46ce154a94af145127483eaac010c0cb40586a4a725f354736ef284019b73ec2637f7d25f788dee5ea06e97` |
| TH_auth | `988e26c258225f34724c9d1356017fe79df2678f354647952c886f67b5f03488` |
| TH_kex | `03663aab56910f6f884bfe51b6093f6f78ea09b84625203244fc24ba61d207f5` |
| ML-KEM shared secret | `8dff12a58ef1e6e44ff7695ee48c0d154486be046e201c214578d26df102679b` |
| X25519 shared secret | `1604de47405352a0bc7334ac8957136052faf874ee0dd4a1486b4bf35976f175` |
| hs | `43a10f678c523023536472318a73d2e376428855b4288449317974dd9e4e34c9` |
| i_hs | `739862cdbd145ffdd74d408cd0c0b1f28b23496aa1c72baff14e75375a749e5a` |
| r_hs | `e4ecb5e14852632fed7f75cf02a85e81368797bc5a9894743d447fbb43343961` |
| fk_i | `94016f3d56f6097acb1c8847da50b8844559e78c37f83dcff5fe0c046ec9b005` |
| fk_r | `c33f56e87b30e3f50ce5ae68729fb92fb0923f92790274dd54df90698a2f8b03` |
| master | `fa8a72342009ef487864bc20c0e19fed62f59d4fdb34c30a4fbd4682e87e221c` |
| TH_final | `b6133ff8227c72aa6eab1a2115409cc929ee37a9079d7fe29ac38dd51f122ef9` |
| i_traffic | `e654f0010466628bee5236ccbac46ec87ad9eb8adb0af1fc9e916a4eb68234f6` |
| r_traffic | `e33d928bf29d2c6221c09129a041f42298b4a455807f251ce2ac4e3b1cd4b56e` |
| dialer key | `ab5132454dd95757f94586b072fc4050d5b96d9d74fde3f79c8f5c0e6f467190` |
| dialer IV | `a50dde6573fde44bfa97cf0f` |
| listener key | `fc823ba317c9c178ddff5dac9b67c8db715acd389b5587be627b8e273e568851` |
| listener IV | `10d34d51cfa3a7ecd199a7c8` |
| session id | `3a8cce4814cf4dea4439473d6b54512362fb3b359319251e93b281f6f52db063` |
| first dialer record (`ping\n`) | `00000016cee3e6f3cfea0be740133ac800e9b079c57c0f200554` |
| first listener record (`pong\n`) | `00000016017bc3eb1a854ff08a47d91b9a60e1127033173b96f8` |

These vectors come from this implementation. They pin it against change;
they are not independent. The primitives are checked against independent
vectors: NIST ACVP for ML-KEM-768 (30 cases), RFC 7748 for X25519, RFC 5869
for HKDF-SHA-256.

## The listener's order of work

1. **Admission, before reading a byte.** No I/O, one short lock, nothing
   refused outright:
   - An address from which a validator completed a handshake in the last 24
     hours (at most 4 per validator) goes to a reserved lane of 64 slots.
     Strangers cannot take or evict those slots.
   - Every other connection is counted by source group: an IPv4 /24 or an
     IPv6 /64. IPv4 peers seen through a dual-stack (`::`) socket arrive as
     `::ffff:a.b.c.d` and are turned back into IPv4 first.
   - A group holding 8 loses its own oldest connection to a new one. When
     the 128 general slots are full, the oldest connection of the group
     holding the most goes.
2. **Messages 1 to 3 within 3 seconds of admission.** The socket timeout is
   re-armed before every read, so a slow sender cannot stretch it. Body
   lengths are checked before anything is allocated.
3. **Cheap checks on message 1:**
   - an unknown version gets a VersionRefused;
   - the domain hash must match;
   - the highest version must not be below the one in use, and there must
     be no downgrade;
   - the listener id must be the listener's own;
   - the dialer must be another member of the consensus validator set.
4. **Message 2.** A fresh nonce and the cookie. No table entry, no clock
   other than the listener's own.
5. **Message 3:**
   - The cookie must be valid for this address, this hello, and the
     current or previous 30-second bucket.
   - The echoed nonce and cookie must be exactly the ones issued on this
     connection.
   - The source group must have failure budget left: 8 failed signatures in
     a burst, one more per second. Addresses in the reserved lane are
     exempt, so a stranger sharing their group cannot spend their budget.
     The table tracks at most 4,096 groups and forgets the least recently
     seen; it never refuses because it is full.
   - Then one ML-DSA-65 verification, at most 4 at once.
6. **After the signature verifies.** The connection leaves the
   pre-authentication pool and the dialer's identity takes over:
   - a handshake rate per validator: 16 in a burst, 4 per second;
   - at most 8 sessions per validator; a new one closes that validator's
     oldest.
   Only then the KEM encapsulation, X25519, the listener's signature, and
   message 4.
7. **Message 5** within 5 seconds, then the session.

On the validator service, after the handshake:

- **Requests.** Waiting for a request may take the request timeout
  (`--timeout-ms`). Once a request has started, the whole line must arrive
  within 60 seconds (or the request timeout, if shorter), however it is
  trickled.
- **Request slots.** Each request takes one of the service's 16 request
  slots, and one of its validator's 4, only while it is handled. An idle or
  slow session holds nothing.
- **Sessions count**, not refused handshakes, toward `--max-connections`.
- **`--max-connections 0`** serves until shutdown. A positive count makes
  the service exit after that many sessions; systemd restarts it, and
  dialers redial. Nothing in the handshake depends on state lost at
  restart (there is no replay cache).
- **Refusals** are logged with their reason and source address, at most 10
  lines per 10 seconds, plus a count of the rest.

## Membership

Who may connect is the **consensus validator set**: the genesis validator
ids, with each one's key from the applied validator registry, read entry
by entry (`active_validator_registry_entries`).

- A malformed entry leaves out only that validator, and it is reported in
  the service's link stats.
- The listener reads the set and its own signer key in a background thread
  every 2 seconds. Connections never cause file or signer I/O. If a read
  fails (for example the registry and the signer disagree during a key
  rotation), the last good set stays in use and the failure is logged.
- When a validator leaves the set, or its key changes, the listener closes
  its sessions within one refresh.
- The dialer reads the set at most every 2 seconds, on its own dials.

## Modes and rollout

The topology file has an optional field `link_encryption`. It is the only
source of the mode; there is no per-host override.

| Mode | Listener accepts | Dialer sends |
| --- | --- | --- |
| `off` (or absent) | plaintext only | plaintext |
| `mixed` | both | the link; plaintext only if the peer answers in plaintext and has never spoken the link with this node |
| `required` | the link only | the link only |

`link_encryption` is not part of `topology_id`, so the topology file can be
changed on one validator at a time without breaking the signed envelopes.

1. Release N ships the code. Each validator gets the topology with
   `"link_encryption": "mixed"` and restarts, one at a time.
2. When all run it, each gets `"required"`.
3. The next topology adds public addresses as each peer's `host`.

A new chain sets `"link_encryption": "required"` in its first topology.

### Mixed mode's limits

**Mixed mode gives no protection against an active attacker.** The
listener still accepts plaintext, and an attacker can inject a plaintext
answer to make a dialer fall back. Two rules narrow this:

- Once a peer has completed a link session with this node, in either
  direction, the dialer never falls back to plaintext for it.
- The listener refuses plaintext envelopes from a peer that has spoken the
  link.

This memory lasts until the process restarts. Use mixed mode for one
release, inside the existing private network. In mixed mode the
pre-authentication deadline also covers the wait for the first byte.

## Versions

A listener that gets a header version it does not speak answers with a
VersionRefused message listing the versions it speaks, then closes. The
dialer reports a version mismatch rather than a failed handshake.

VersionRefused itself is not authenticated: there are no keys yet. Downgrade
protection works as in TLS 1.3. Message 1 carries the dialer's highest
version, and both signatures cover message 1. A listener that speaks a
higher version than the one in use, which the dialer also speaks, refuses
the handshake.

To introduce `pflink/2`:

- A v2 dialer sends version 2 with highest version 2.
- A v1 listener answers VersionRefused 1..1, and the dialer retries with
  version 1 and highest version 2.
- A v2 listener that sees version 1 with highest version 2 knows it is
  being downgraded and refuses.

The chain's `protocol_version` is part of the domain hash because the
transport layer already requires validators to agree on it (topology
checks and envelope signatures). A change of protocol version is a
coordinated upgrade either way.

## Public addresses

A peer's `host` in the topology is the address others dial; with
`required` it may be a public address or a DNS name. The validator service
binds `--bind-host` (default: its own `host`) on its `p2p_port`.

- Plaintext listeners still refuse public and wildcard binds.
- With `required`, the validator service may bind a public address,
  `0.0.0.0` or `::`.
- The older single-purpose listeners (`transport-listen`,
  `transport-batch-listen`, `transport-batch-serve`,
  `transport-block-vote-listen`) stay plaintext and private-only.
- The legacy duplicate-block lookup is plaintext RPC to a peer's RPC port,
  used only to understand old releases' rejections. It is not made at all
  under `required`, where no such peer can exist.

## Cost

Measured on this machine's loopback, by `handshake_cost_on_loopback` (20
handshakes, each end in its own thread): see the PR for the numbers of the
current build. Each handshake does, on each side:

- one ML-DSA-65 signature and one verification;
- one ML-KEM-768 key generation (dialer) or encapsulation (listener) and
  one decapsulation (dialer);
- one X25519 key pair and agreement;
- a few HMAC and HKDF calls.

Between validators, sessions are pooled. Vote, proposal, health and, with
the link on, batch requests reuse one session per peer. A round therefore
pays a handshake only when a pooled session is gone. A new session adds two
round trips (Hello/Challenge, Auth/Accept) before the first request, on
top of TCP's one; across continents at 150 ms round trip, that is about
300 ms once per peer per session. With the link off, batches still use one
connection each, as before.

## Formal model

`formal/pflink1/pflink1.pv`, run by `formal/pflink1/run` (ProVerif 2.05).
It models the attacker as controlling the network and running its own
registered validator, and gives it both validators' long-term keys and
cookie keys after the sessions (forward secrecy). It checks:

- secrecy of the session's traffic key;
- injective agreement on both identities and the key, in both directions.

There are two variants: every X25519 secret given to the attacker (what a
quantum attacker would have), and every ML-KEM secret given to it. A
negative control removes the listener's check of the dialer's signature.

Results of ProVerif 2.05 on 30 November 2026:

| Query | Model | X25519 broken | ML-KEM broken | Control |
| --- | --- | --- | --- | --- |
| dialer's secret stays secret (also after long-term keys leak) | true | true | true | true |
| listener's secret stays secret (also after long-term keys leak) | true | true | true | **false** |
| listener done => dialer agreed (injective) | true | true | true | **false** |
| dialer done => listener agreed (injective) | true | true | true | true |
| an honest session completes (must be false: reachable) | false | false | false | false |

The control fails exactly the properties the removed check protects,
which shows the model is not vacuous. The model does not cover byte
layouts, lengths, versions, admission, timeouts or the record layer beyond
authenticated encryption, and its primitives are ideal.

## Threat model

Protected against an attacker on the network path:

- Reading validator traffic, now or later with a quantum computer, as long
  as ML-KEM-768 or X25519 holds.
- Changing, dropping, repeating, reordering or reflecting records
  undetected.
- Posing as a validator without its ML-DSA-65 key. That includes replaying
  a recorded handshake, even one whose ephemeral secrets later leaked: the
  dialer's signature covers the listener's fresh nonce.
- Joining from another chain, genesis or protocol version.
- Making a validator sign, encapsulate or run more than a bounded number of
  signature checks for anyone not authenticated. The listener signs only
  after a valid dialer signature on a fresh challenge. This holds across
  restarts, because nothing depends on a cache.
- Using one session to send another validator's envelopes.
- A validator's sessions surviving its removal from the set or a key
  change, beyond one refresh (2 seconds).

Not protected:

- **Traffic analysis.** Sizes, timing and who talks to whom are visible,
  and node ids travel in clear.
- **Floods at the IP or TCP layer.** A flood that fills the link, the
  kernel's accept queue or the machine's threads is outside this layer.
- **Attackers in a validator's own network.** An attacker with many
  connections from the same /24 or /64 as a validator can slow that
  validator's handshakes, until the validator has completed one handshake
  from that address. After that its address is in the reserved lane. A
  validator that has never connected from its current address is not
  protected against such an attacker.
- **Floods from many networks.** Such a flood competes with
  first-time-from-this-address validators for the 128 general slots
  (eviction favours small groups).
- **A stolen validator key.** It can open links as that validator until the
  registry changes. Old sessions stay confidential (ephemeral keys).
- **Mixed mode**, as above.
- **Memory hygiene, in part.** Raw secrets live in zeroizing buffers:
  - the shared secrets, the handshake, Finished and master secrets, and
    the traffic secrets and keys;
  - the X25519 private key and shared secret, the ML-KEM decapsulation key
    and shared secret, and the ChaCha20-Poly1305 keys, which their crates
    (`x25519-dalek`, `fips203`, `chacha20poly1305`) zeroize on drop.

  Two things are not zeroized:
  - the internal state of the `hmac` and `hkdf` objects, which are
    short-lived and dropped at once;
  - temporaries on the stack inside those crates' computations.

## Not tested

- Links across real distance and real public addresses.
- An outside cryptographic review.
- The dialer's signing through a real signer socket during a node test.
  The signer itself is tested to sign only the two message shapes.
