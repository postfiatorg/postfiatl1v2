# The Closed Internet (PFNET/1)

**SPEC ONLY / NOT YET LIVE** · Gateway and transport proposal against `db159c4e1`.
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
| Dark, for provisioned peers | A local signed roster binds peer ID, service, allowed addresses, transport keys, KEM profile, admission key ID and validity interval. | No wildcard peer or IP-only pinhole. An unknown key can request no application work. |
| Recovery | An independently provisioned management path checks a signed, monotonically newer roster against an offline trust anchor. | Refuse rollback, ambiguous key ownership or an expired roster. Resume through fresh admission only. |

Start from a pinned, expiring roster even when the chain has stopped. Use local
monotonic deadlines for handshakes and sessions. Check roster validity against
a trusted clock with a specified uncertainty bound. If time cannot be established,
use recovery only. No knock depends on a newly finalized block. A lost peer
key requires authenticated reprovisioning. During planned rotation allow two
explicitly authorized epochs for a bounded overlap, then erase the old key and
close its sessions. Revocation overrides overlap and cached capabilities.

## Proposed connection state machine

1. **Unverified.** Apply global, service and source byte and packet budgets before
   expensive work. A return-routability cookie authenticates only the apparent
   path. Limit replies to bytes received until it is verified. Store no KEM
   secret in the cookie. A new address repeats path validation.
2. **Admitted to handshake.** A short-lived, single-use request authenticates
   the roster key ID, both endpoints, service, profile, key epochs, nonce and
   challenge. Reserve its replay entry atomically in a bounded per-peer partition.
   Refuse new work on exhaustion without evicting unexpired entries. Rotate the
   challenge secret on restart so old requests cannot recreate a session.
3. **Negotiating.** Use one reviewed mutually authenticated KEM handshake for
   initial establishment and replacement. Pin its exact revision and test
   vectors before implementation. Bind the admission transcript digest,
   protocol name, suite, roles, chain and service in its authenticated context.
   Verify peer keys against the roster. Require fresh per-session ephemeral
   secrets, both key confirmations and transcript agreement before forwarding.
   No early data, server-wide ephemeral reuse, custom Noise token sequence or
   automatic classical fallback. A PSK profile must implement its complete
   specified mixing rules, including ephemeral mixing, on both sides.
4. **Established.** Use the profile's distinct directional traffic keys and
   nonce spaces. Authenticate the session, epoch, direction, sequence, type
   and length. For datagrams, advance the replay window only after successful
   authentication. For streams require the next sequence. Reject oversized
   records before buffering. Never restore a traffic key after loss of its
   counter. Reject simultaneous installs of the same key and epoch.
5. **Replacing or closed.** Start a full fresh handshake before the first of
   the reviewed suite's byte, message, counter and time limits. A new session
   has a fresh ID and keys. Switch sending only on confirmation, allow bounded
   receive overlap, then erase retired keys. Abort on exhaustion, timeout,
   revocation or idle expiry even when replacement fails. Erase ephemeral
   secrets on completion or error. There is no independent rekey protocol.

The protocol choice remains open. Noise describes transcript discipline.
PQ WireGuard supplies a KEM construction to evaluate. Rosenpass can refresh a
WireGuard PSK independently. These papers do not establish a security reduction
for combining those mechanisms with admission. An implementation needs a
reviewed composition, concrete algorithms and limits, key-validation rules,
independent vectors and an analysis of compromise before and after key erasure.
A hybrid using only one PQ family retains that family's failure risk.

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
| [4] Handshake transcript and directional cipher states evolve separately | Bind admission to the handshake and install independent send and receive keys | `check_complete_wire_frame` checks syntax only | No Noise state machine or interoperability vectors |
