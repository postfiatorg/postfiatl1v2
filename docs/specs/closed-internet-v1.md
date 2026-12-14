# The Closed Internet (PFNET/1)

**Handshake library implemented · Gateway not deployed.**
PFNET would admit an authenticated peer to one named service. It would confer no
authority to sign, spend, vote or change routing policy. The design below replaces
the draft's bespoke handshake, encrypted state cookies and block-height knocks.
There is no interoperable `pflink/2` wire format in this release.

## What an existing node checks

`crates/network/src/lib.rs` defines `NetworkFrameProfile::Root` and `Legacy`.
`check_frame_limit_for_profile` rejects zero and values above the respective
`MAX_PROFILE_NETWORK_FRAME_BYTES` (128 MiB) and `MAX_LEGACY_NETWORK_FRAME_BYTES`
(4 MiB). `check_complete_wire_frame` checks length and exactly one final newline.
`network_payload_hash` binds the network domain and payload. A peer able to
construct a frame can compute its hash. These checks cannot authenticate a
remote service, hide a route or supply replay protection for a tunnel.

Run `cargo test --manifest-path crates/network/Cargo.toml --lib`. The tests
`exact_wire_edges`, `legacy_cannot_select_root_limit` and
`payload_hash_commits_to_chain_domain` exercise this boundary. The frame ceiling
is a limit on inner messages, never a pre-authentication allocation budget.

The node already has a narrower authenticated channel. In
`crates/node/src/transport_session.rs`, `initiate` and `accept` exchange
ephemeral ML-KEM-1024 material. `HelloMode` selects link or vote key
authentication. `directional_records_bind_sequence_and_transcript` tests
record separation. That validator channel does not provide PFNET routing,
service capabilities or a peer admission roster.

## Proposed admission model

| Endpoint | Authority | Fail-closed behavior |
| --- | --- | --- |
| Edge, for browsers and public clients | A public endpoint terminates an authenticated transport. It sees requests. A scoped, expiring capability names the service, caller, quota and policy epoch. | Reject a missing or stale capability for restricted calls. No route from the browser listener to consensus or signing sockets. |
| Dark, for provisioned peers | A local signed roster binds peer ID, service, allowed addresses, static keys, pair PSK epoch, capability digest and validity interval. | No wildcard peer or IP-only pinhole. An unknown key can request no application work. |
| Recovery | An independently provisioned management path checks a signed, monotonically newer roster against an offline trust anchor. | Refuse rollback, ambiguous key ownership or an expired roster. Resume through fresh admission only. |

Start from a pinned, expiring roster even when the chain has stopped. Use local
monotonic deadlines for handshakes and sessions. Check roster validity against
a trusted clock with a specified uncertainty bound. If time cannot be established,
use recovery only. No knock depends on a newly finalized block. A lost peer
key requires authenticated reprovisioning. During planned rotation allow two
explicitly authorized epochs for a bounded overlap, then erase the old key and
close its sessions. Revocation overrides overlap and cached capabilities.

## Dark-service handshake

`crates/network/src/pfnet.rs` pins [Noise revision 34](https://noiseprotocol.org/noise.html)
`Noise_IKpsk2_25519_ChaChaPoly_SHA256` through Snow 0.10.3. Provision both static X25519 keys
and a high-entropy, independent 32-byte pair PSK through an authenticated channel. A separate
Rosenpass exchange can supply this PSK. The library assumes installation, epoch agreement and
secrecy. It implements no KEM exchange or fallback. Compromise of the PSK removes the additional
symmetric protection. The first IK message precedes PSK injection and must carry no service data.

1. Resolve a **local**, authorized roster entry. Validate the capability, audience, expiry and
   revocation before constructing `Admission`. The client contributes a fresh 32-byte nonce.
   Encode C as ASCII `PFNET/1`, one zero byte, ASCII suite name, chain ID digest, service ID digest,
   capability digest, BE64 epoch, initiator static, responder static and nonce. All digests are
   SHA-256 of the provisioned canonical bytes. Each field except prefix, suite and epoch is 32 bytes.
2. Rate-limit the listener before issuing a 32-byte challenge. Require at least that much request
   data. `CookieKey::challenge` returns HMAC-SHA256 over ASCII `PFNET/1/cookie`, one zero byte,
   IP version byte (4 or 6), raw address, BE16 source port, BE64 floor(responder seconds/30), C.
   Use a fresh random responder secret on restart. Accept only the current slot. An address change
   or slot boundary requires a new challenge. Check the tag before constructing responder Noise state.
   This stateless path check conveys no identity, service privilege or replay immunity within a slot.
3. The Noise prologue is `C || cookie`. The responder static is the IK pre-message.
   The 96-byte initiator message uses `e, es, s, ss`. Verify the decrypted static against the roster.
   The 48-byte response uses `e, ee, se, psk`. Both payloads are empty. Snow performs the standard
   PSK-pattern ephemeral mixing and Split. No custom tokens or separate admission signatures exist.
4. Use the final Noise handshake hash as channel binding. The initiator sends it as the first
   encrypted transport record (48 bytes). Only `Pending::confirm` releases the responder stream.
   A replayed first packet can cost a handshake but cannot reuse confirmation against fresh
   responder ephemerals. The gateway must bound pending state, rate-limit even valid cookies,
   recheck policy on dispatch and close on authentication failure, timeout or revocation.
5. Use ordered streams with independent counters. Reconnect with fresh ephemerals and nonce
   before key expiry or counter exhaustion. Never restore an old traffic key after losing its counter.
   Datagram replay windows, automatic key installation, roster distribution and gateway routing
   remain outside this library.

`cookie_roster_prologue_and_key_confirmation` exercises both peers, changed capabilities,
wrong pair PSKs or static keys, stale or rebound cookies, cross-handshake confirmation and transport replay.
Independent interoperability vectors and review of provisioning and service policy remain release gates.

## Service isolation and release evidence

Separate control traffic, authenticated service requests and unverified work
into bounded queues with reserved capacity. Charge bytes, concurrent sessions
and expensive operations independently. Dispatch only to the authorized
service and recheck application credentials there. A future `ServiceBondV1`
would require independently verifiable evidence and an adjudication rule.
Disconnects, queue saturation and unauthenticated packets cannot establish fault.
No bond or automatic penalty is defined here.

Before enabling a route, exercise both peers during a halted chain, stale or
revoked keys, simultaneous replacement, counter exhaustion, duplicate packets,
a full replay partition and a restart mid-handshake. Confirm that no plaintext
reaches the service on any failed transcript, that an unrelated peer still
progresses and that old keys cannot reopen the session. Measure amplification,
peak memory, tail handshake latency and service throughput under contention.
The gateway still observes timing and endpoints. Neither anonymity nor
resistance to link saturation follows from encryption.

## Appendix: Academic Literature & Standards

The entries retain the catalog metadata. The current byline for entry 2 lists Fiona Johanna Weber. The whitepaper at entry 3 credits Karolin Varner, Benjamin Lipp, Wanja Zaeske, Lisa Schmidt and Prabhpreet Dua.

1. [WireGuard: Next Generation Kernel Network Tunnel](https://www.wireguard.com/papers/wireguard.pdf) — Jason A. Donenfeld (2017).
2. [Post-Quantum WireGuard](https://eprint.iacr.org/2020/379) — Andreas Hulsing, Kai-Chun Ning, Peter Schwabe, Florian Weber, Philip R. Zimmermann (2021).
3. [Rosenpass: Post-Quantum-Secure WireGuard Key Exchange](https://rosenpass.eu/whitepaper.pdf) — Karolin Varner, Benjamin Lipp, Lisa Schmidt, Franziskus Kiefer, Wanja Zaeske (2023).
4. [The Noise Protocol Framework](https://noiseprotocol.org/noise.pdf) — Trevor Perrin (2018).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] Peer key selects allowed routing scope | Bind a roster entry to one service and route | `crates/network/src/lib.rs` · `NetworkDomain` | No cryptokey routing or tunnel implementation |
| [2] KEM exchanges authenticate peers and derive fresh keys | Require a pinned reviewed construction and per-session secrets | `verify_message_payload_for_profile` checks inner framing | No PFNET KEM integration or composition proof |
| [3] A separate PQ exchange can refresh a tunnel PSK | Evaluate independent key refresh without exporting ephemeral state in cookies | `network_payload_hash` supplies no secret | No refresh daemon or authenticated key installation |
| [4] Handshake transcript and directional cipher states evolve separately | Bind admission to the handshake and install independent send and receive keys | `check_complete_wire_frame` checks syntax only | Noise state machine in `crates/network/src/pfnet.rs`. Independent vectors remain open |
